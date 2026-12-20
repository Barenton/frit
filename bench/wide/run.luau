--!strict
--!nolint DeprecatedApi
-- What receiving messages of 1 to 16 arguments costs each side, under Lune with the test
-- build's link. `run.sh` builds the modules this requires and runs it.
--
-- Each case fires a packet's worth of one event, flushes, and times the step that delivers
-- it: the link's own small cost, then decoding and dispatch to a listener that does nothing.
-- A row gives the median over the repeats, per message, and the bytes the most common step
-- allocated, per packet.

local Client = require("./net/client")
local Memory = require("./net/Memory")
local Server = require("./net/server")
local process = (require :: any)("@lune/process")

local WIDTHS = { 1, 2, 3, 4, 6, 8, 12, 16 }
-- Packets of one message, then of 32, which the batched events share a packet for.
local CASES: { { Kind: string, Messages: number } } = {
	{ Kind = "Reliable", Messages = 1 },
	{ Kind = "Reliable", Messages = 32 },
	{ Kind = "Batched", Messages = 32 },
}
local WARMUP = 30
local repeats = tonumber(process.args[1]) or 300

local player = Memory.Player
local values: { number } = table.create(16, 0)
for index = 1, 16 do
	values[index] = index * 7
end

local received = 0
local function listener()
	received += 1
end

-- The events by name, each from the side that fires it.
local events: { [string]: any } = {}
local serverEvents: { [string]: any } = Server.Wide :: any
local clientEvents: { [string]: any } = Client.Wide :: any
for _, width in WIDTHS do
	for _, kind in { "Reliable", "Batched" } do
		local up = `Up{kind}{width}`
		local down = `Down{kind}{width}`
		events[up] = clientEvents[up]
		events[down] = serverEvents[down]
		serverEvents[up].On(listener)
		clientEvents[down].On(listener)
	end
end

Server.Start()
local started = Memory.Spawn(Client.StartAsync)
Memory.Settle()
assert(started[1] == true, "the client did not start")

local function fire(direction: string, event: any, width: number)
	local ok
	if direction == "Up" then
		ok = event.Fire(table.unpack(values, 1, width))
	else
		ok = event.Fire(player, table.unpack(values, 1, width))
	end
	assert(ok, "a message was refused")
end

local function flush(direction: string)
	if direction == "Up" then
		Client.Flush()
	else
		Server.Flush()
	end
end

-- Returns the median time per message in nanoseconds and the most common bytes a step
-- allocated.
local function measure(direction: string, kind: string, width: number, messages: number)
	local event = events[`{direction}{kind}{width}`]
	local times: { number } = {}
	local counts: { [number]: number } = {}
	local common, commonCount = 0, 0
	for round = 1, WARMUP + repeats do
		for _ = 1, messages do
			fire(direction, event, width)
		end
		flush(direction)
		local heap = collectgarbage("count")
		local start = os.clock()
		Memory.Step(1)
		local seconds = os.clock() - start
		local bytes = math.round((collectgarbage("count") - heap) * 1024)
		if round == WARMUP then
			received = 0
		elseif round > WARMUP then
			table.insert(times, seconds)
			counts[bytes] = (counts[bytes] or 0) + 1
			if counts[bytes] > commonCount then
				common, commonCount = bytes, counts[bytes]
			end
		end
	end
	assert(received == repeats * messages, `{direction}{kind}{width}: {received} delivered`)
	table.sort(times)
	return times[math.ceil(#times / 2)] / messages * 1e9, common
end

print(`{repeats} packets a case`)
print("direction delivery messages width ns/message bytes/packet")
for _, direction in { "Up", "Down" } do
	for _, case in CASES do
		local kind, messages = case.Kind, case.Messages
		for _, width in WIDTHS do
			local nanoseconds, bytes = measure(direction, kind, width, messages)
			print(
				string.format(
					"%-4s %-8s %2d %2d %6.0f %6d",
					direction,
					kind,
					messages,
					width,
					nanoseconds,
					bytes
				)
			)
		end
	end
end
