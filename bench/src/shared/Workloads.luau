--!strict

local Messages = require(script.Parent.Messages)

export type Stream = {
	Message: Messages.MessageName,
	PerSecond: number,
	-- Entities for Movement, items for Inventory.
	Variant: number?,
	-- Sent once, in the first measured tick.
	Burst: number?,
	-- Sent to every client with one call instead of one call per client.
	Broadcast: boolean?,
}
export type Workload = {
	Name: string,
	Streams: { Stream },
	-- What the clients send to the server's decoder in place of valid packets: random bytes, or
	-- valid packets cut short.
	Malformed: ("Random" | "Truncated")?,
	MalformedPerSecond: number?,
	-- Sent during warmup only. The server keeps these packets for the clients to truncate.
	SeedStreams: { Stream }?,
	-- One client leaves and one joins every ChurnSeconds.
	ChurnSeconds: number?,
}
export type Profile = {
	WarmupSeconds: number,
	MeasureSeconds: number,
	DrainSeconds: number,
	Repeats: number,
}

local function movement(entities: number, perSecond: number): Stream
	return {
		Message = "Movement",
		PerSecond = entities * perSecond,
		Variant = entities,
		Broadcast = true,
	}
end

-- Slow enough that every packet holds one message.
local SEED: { Stream } = { { Message = "ChatToServer", PerSecond = 2 } }

local MIXED: { Stream } = {
	{ Message = "SmallCommand", PerSecond = 10 },
	movement(50, 20),
	{ Message = "Input", PerSecond = 60 },
	{ Message = "Inventory", PerSecond = 1, Variant = 16 },
	{ Message = "ChatToServer", PerSecond = 1 },
	{ Message = "ChatToClient", PerSecond = 1, Broadcast = true },
}

local LIST: { Workload } = {
	{ Name = "SmallCommand/1", Streams = { { Message = "SmallCommand", PerSecond = 1 } } },
	{ Name = "SmallCommand/10", Streams = { { Message = "SmallCommand", PerSecond = 10 } } },
	{ Name = "SmallCommand/60", Streams = { { Message = "SmallCommand", PerSecond = 60 } } },
	{ Name = "Movement/50x20", Streams = { movement(50, 20) } },
	{ Name = "Movement/50x60", Streams = { movement(50, 60) } },
	{ Name = "Movement/200x20", Streams = { movement(200, 20) } },
	{ Name = "Movement/200x60", Streams = { movement(200, 60) } },
	{ Name = "Input/60", Streams = { { Message = "Input", PerSecond = 60 } } },
	{
		Name = "Inventory/16",
		Streams = { { Message = "Inventory", PerSecond = 1, Variant = 16 } },
	},
	{
		Name = "Inventory/128",
		Streams = { { Message = "Inventory", PerSecond = 1, Variant = 128 } },
	},
	{
		Name = "Chat/1",
		Streams = {
			{ Message = "ChatToServer", PerSecond = 1 },
			{ Message = "ChatToClient", PerSecond = 1, Broadcast = true },
		},
	},
	{ Name = "Mixed", Streams = MIXED },
	{ Name = "Burst/500", Streams = { { Message = "SmallCommand", PerSecond = 0, Burst = 500 } } },
	{ Name = "Idle", Streams = {} },
	{ Name = "Malformed/Random", Streams = {}, Malformed = "Random", MalformedPerSecond = 60 },
	{
		Name = "Malformed/Truncated",
		Streams = {},
		Malformed = "Truncated",
		MalformedPerSecond = 60,
		SeedStreams = SEED,
	},
	-- Last, because it changes which clients are connected.
	{ Name = "JoinLeave", Streams = MIXED, ChurnSeconds = 5 },
}

local PROFILES: { [string]: Profile } = {
	Smoke = { WarmupSeconds = 1, MeasureSeconds = 3, DrainSeconds = 1, Repeats = 1 },
	Short = { WarmupSeconds = 3, MeasureSeconds = 15, DrainSeconds = 1, Repeats = 3 },
	Baseline = { WarmupSeconds = 5, MeasureSeconds = 60, DrainSeconds = 2, Repeats = 5 },
}

return table.freeze({
	List = table.freeze(LIST),
	Profiles = table.freeze(PROFILES),
})
