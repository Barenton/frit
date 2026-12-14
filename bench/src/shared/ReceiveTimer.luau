--!strict

local Subject = require(script.Parent.Subject)

-- Times a subject's remote handler from outside. The harness connects one handler to the
-- subject's remote before the subject does and one after, and the time between the two is the
-- time the subject spent decoding and dispatching.
--
-- Which of the two the engine runs first depends on its signal behavior, so that is found
-- with a signal of the harness's own before any packet arrives. A packet cannot decide it: a
-- client that joins late is handed its queued calls while only the first handler is connected.
-- Listeners report whether they ran inside the bracket, and a run where they did not has no
-- valid receive time.

export type Side = "Server" | "Client"
export type Order = "Unknown" | "ConnectionOrder" | "ReverseOrder"
export type ReceiveTimer = {
	Side: Side,
	Order: Order,
	OpenedAt: number?,
	-- Handler time since the last TakeSeconds.
	Seconds: number,
	Packets: number,
	BufferBytes: number,
	-- The largest buffer since the owner last cleared it.
	MaxPacketBytes: number,
	-- Edges that did not pair up: a closing edge with no bracket open, an opening edge with
	-- one already open, or a bracket still open once its packet had been handled.
	Unmatched: number,
	OnPacket: (sender: Player?, reliable: boolean, payload: any) -> (),
}

-- Finds which of two handlers connected to one signal the engine runs first.
local function detectOrderAsync(): Order
	local probe = Instance.new("BindableEvent")
	local first: Order = "Unknown"
	local ran = 0

	local function connect(order: Order)
		probe.Event:Connect(function()
			if first == "Unknown" then
				first = order
			end
			ran += 1
		end)
	end

	connect("ConnectionOrder")
	connect("ReverseOrder")
	probe:Fire()
	while ran < 2 do
		task.wait()
	end
	probe:Destroy()
	return first
end

local function new(
	side: Side,
	order: Order,
	onPacket: (sender: Player?, reliable: boolean, payload: any) -> ()
): ReceiveTimer
	return {
		Side = side,
		Order = order,
		OpenedAt = nil,
		Seconds = 0,
		Packets = 0,
		BufferBytes = 0,
		MaxPacketBytes = 0,
		Unmatched = 0,
		OnPacket = onPacket,
	}
end

local function open(timer: ReceiveTimer)
	if timer.OpenedAt then
		timer.Unmatched += 1
	end
	timer.OpenedAt = os.clock()
end

local function close(timer: ReceiveTimer, now: number)
	local openedAt = timer.OpenedAt
	if openedAt then
		timer.Seconds += now - openedAt
		timer.OpenedAt = nil
	else
		timer.Unmatched += 1
	end
end

local function count(timer: ReceiveTimer, sender: Player?, payload: any, reliable: boolean)
	timer.Packets += 1
	if type(payload) == "buffer" then
		local length = buffer.len(payload)
		timer.BufferBytes += length
		timer.MaxPacketBytes = math.max(timer.MaxPacketBytes, length)
	end
	timer.OnPacket(sender, reliable, payload)
end

-- `opensUnder` is the handler order in which this connection is the first of the pair to run.
local function connect(timer: ReceiveTimer, remote: Subject.Remote, opensUnder: Order)
	local reliable = remote.Reliable

	local function edge(sender: Player?, payload: any)
		local now = os.clock()
		if timer.Order == opensUnder then
			count(timer, sender, payload, reliable)
			open(timer)
		else
			close(timer, now)
		end
	end

	local instance = remote.Instance
	if timer.Side == "Server" then
		(instance :: RemoteEvent).OnServerEvent:Connect(edge)
	else
		(instance :: RemoteEvent).OnClientEvent:Connect(function(payload: any)
			edge(nil, payload)
		end)
	end
end

-- Connect before the subject is loaded.
local function connectBefore(timer: ReceiveTimer, remote: Subject.Remote)
	connect(timer, remote, "ConnectionOrder")
end

-- Connect after the subject is loaded.
local function connectAfter(timer: ReceiveTimer, remote: Subject.Remote)
	connect(timer, remote, "ReverseOrder")
end

-- Returns the handler time since the last call. It is called between packets, never from
-- inside a handler, so a bracket that is open here lost its closing edge.
local function takeSeconds(timer: ReceiveTimer): number
	if timer.OpenedAt then
		timer.Unmatched += 1
		timer.OpenedAt = nil
	end
	local seconds = timer.Seconds
	timer.Seconds = 0
	return seconds
end

return table.freeze({
	new = new,
	DetectOrderAsync = detectOrderAsync,
	ConnectBefore = connectBefore,
	ConnectAfter = connectAfter,
	TakeSeconds = takeSeconds,
})
