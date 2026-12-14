--!strict

local ReplicatedStorage = game:GetService("ReplicatedStorage")
local RunService = game:GetService("RunService")
local Workspace = game:GetService("Workspace")

-- Asks when in a frame the engine sends remote calls. A call is made at each of several
-- points of every frame, and the receiver notes when each arrived and in which of its own
-- frames. If calls made early and late in a frame arrive together, holding a message until
-- a flush on Heartbeat costs it nothing.

type Entry = {
	FiredClock: number,
	ArrivedClock: number,
	LatencySeconds: number,
	ReceiverFrame: number,
}
-- By kind of remote, then the sender's frame, then the point of that frame.
type Log = { [string]: { [number]: { [string]: Entry } } }
type Listening = { Log: Log, Stop: () -> () }

local FOLDER_NAME = "BenchProbeSendTiming"
local KINDS = { "Reliable", "Unreliable" }
-- In the order they come in a frame. PreRender only fires on a client.
local POINTS = { "PreRender", "PreSimulation", "Heartbeat", "AfterHeartbeat" }
local PRE_RENDER = 1
local PRE_SIMULATION = 2
local HEARTBEAT = 3
local AFTER_HEARTBEAT = 4
local FRAMES = 300
-- Work done between a frame's PreSimulation call and its Heartbeat call, so that early and
-- late are far enough apart to tell whether they left together.
local BUSY_SECONDS = 0.004
local PAYLOAD_BYTES = 21
local SETTLE_SECONDS = 1
local WAIT_SECONDS = 30

-- Fires from every point of FRAMES frames on each kind of remote in turn. A frame is counted
-- from its PreSimulation, so a PreRender call belongs to the frame that is about to start.
local function sendAllAsync(fire: (kind: string, payload: buffer) -> ())
	for _, kind in KINDS do
		local frame = 0
		local function send(point: number, ofFrame: number)
			local payload = buffer.create(PAYLOAD_BYTES)
			buffer.writeu32(payload, 0, ofFrame)
			buffer.writeu8(payload, 4, point)
			buffer.writef64(payload, 5, Workspace:GetServerTimeNow())
			buffer.writef64(payload, 13, os.clock())
			fire(kind, payload)
		end

		local connections = {
			RunService.PreSimulation:Connect(function()
				frame += 1
				send(PRE_SIMULATION, frame)
				local busyUntil = os.clock() + BUSY_SECONDS
				local spins = 0
				while os.clock() < busyUntil do
					spins += 1
				end
			end),
			RunService.Heartbeat:Connect(function()
				send(HEARTBEAT, frame)
				-- Runs once every Heartbeat handler has returned.
				task.defer(send, AFTER_HEARTBEAT, frame)
			end),
		}
		if RunService:IsClient() then
			table.insert(
				connections,
				RunService.PreRender:Connect(function()
					send(PRE_RENDER, frame + 1)
				end)
			)
		end

		repeat
			task.wait()
		until frame >= FRAMES
		for _, connection in connections do
			connection:Disconnect()
		end
		task.wait(SETTLE_SECONDS)
	end
end

local function listen(connect: (kind: string, onPayload: (payload: buffer) -> ()) -> ()): Listening
	local log: Log = {}
	local receiverFrame = 0
	local heartbeat = RunService.Heartbeat:Connect(function()
		receiverFrame += 1
	end)
	for _, kind in KINDS do
		local frames: { [number]: { [string]: Entry } } = {}
		log[kind] = frames
		connect(kind, function(payload: buffer)
			local frame = buffer.readu32(payload, 0)
			local entries = frames[frame]
			if not entries then
				entries = {}
				frames[frame] = entries
			end
			entries[POINTS[buffer.readu8(payload, 4)]] = {
				FiredClock = buffer.readf64(payload, 13),
				ArrivedClock = os.clock(),
				LatencySeconds = Workspace:GetServerTimeNow() - buffer.readf64(payload, 5),
				ReceiverFrame = receiverFrame,
			}
		end)
	end
	return {
		Log = log,
		Stop = function()
			heartbeat:Disconnect()
		end,
	}
end

local function median(values: { number }): number?
	if #values == 0 then
		return nil
	end
	table.sort(values)
	return values[math.ceil(#values / 2)]
end

local function mean(values: { number }): number?
	if #values == 0 then
		return nil
	end
	local sum = 0
	for _, value in values do
		sum += value
	end
	return sum / #values
end

-- For each point: how long its calls took, and how its calls compare with the Heartbeat call
-- of the same frame. The two clocks in a gap belong to one process, so a gap is exact where a
-- latency rests on the client's estimate of the server's clock.
local function summarize(log: Log): { [string]: any }
	local summary = {}
	for _, kind in KINDS do
		local points = {}
		for _, point in POINTS do
			local latencies: { number } = {}
			local firedAfter: { number } = {}
			local arrivedAfter: { number } = {}
			local framesAfter: { [string]: number } = {}
			for _, entries in log[kind] do
				local entry = entries[point]
				local reference = entries.Heartbeat
				if entry then
					table.insert(latencies, entry.LatencySeconds * 1000)
					if reference and entry ~= reference then
						table.insert(firedAfter, (entry.FiredClock - reference.FiredClock) * 1000)
						table.insert(
							arrivedAfter,
							(entry.ArrivedClock - reference.ArrivedClock) * 1000
						)
						local key = tostring(entry.ReceiverFrame - reference.ReceiverFrame)
						framesAfter[key] = (framesAfter[key] or 0) + 1
					end
				end
			end
			points[point] = {
				Arrived = #latencies,
				LatencyMs = median(latencies),
				LatencyMeanMs = mean(latencies),
				FiredAfterHeartbeatMs = median(firedAfter),
				ArrivedAfterHeartbeatMs = median(arrivedAfter),
				ArrivedAfterHeartbeatMeanMs = mean(arrivedAfter),
				ReceiverFramesAfterHeartbeat = framesAfter,
			}
		end
		summary[kind] = points
	end
	return summary
end

local function createRemotes(): Folder
	local folder = Instance.new("Folder")
	folder.Name = FOLDER_NAME
	local reliable = Instance.new("RemoteEvent")
	reliable.Name = "Reliable"
	reliable.Parent = folder
	local unreliable = Instance.new("UnreliableRemoteEvent")
	unreliable.Name = "Unreliable"
	unreliable.Parent = folder
	folder.Parent = ReplicatedStorage
	return folder
end

-- Server half. `requestAsync` runs a step on the client and returns its answer.
local function serverAsync(player: Player, requestAsync: (step: string) -> any): { [string]: any }
	local folder = createRemotes()
	local function remoteOf(kind: string): any
		return folder:FindFirstChild(kind)
	end

	requestAsync("Listen")
	sendAllAsync(function(kind: string, payload: buffer)
		remoteOf(kind):FireClient(player, payload)
	end)
	local toClient = requestAsync("Report")

	local listening = listen(function(kind: string, onPayload: (payload: buffer) -> ())
		remoteOf(kind).OnServerEvent:Connect(function(sender: Player, payload: buffer)
			if sender == player then
				onPayload(payload)
			end
		end)
	end)
	requestAsync("Send")
	task.wait(SETTLE_SECONDS)
	listening.Stop()
	local toServer = summarize(listening.Log)

	folder:Destroy()
	return {
		Frames = FRAMES,
		BusyMs = BUSY_SECONDS * 1000,
		ServerToClient = toClient,
		ClientToServer = toServer,
	}
end

local clientListening: Listening? = nil

-- Client half, one step at a time.
local function clientAsync(step: string): any
	local folder = ReplicatedStorage:WaitForChild(FOLDER_NAME, WAIT_SECONDS)
	assert(folder, "probe remotes did not replicate")
	for _, kind in KINDS do
		assert(folder:WaitForChild(kind, WAIT_SECONDS), "probe remote did not replicate")
	end
	local function remoteOf(kind: string): any
		return folder:FindFirstChild(kind)
	end

	if step == "Listen" then
		clientListening = listen(function(kind: string, onPayload: (payload: buffer) -> ())
			remoteOf(kind).OnClientEvent:Connect(onPayload)
		end)
	elseif step == "Report" then
		local listening = assert(clientListening, "Report before Listen")
		listening.Stop()
		return summarize(listening.Log)
	elseif step == "Send" then
		sendAllAsync(function(kind: string, payload: buffer)
			remoteOf(kind):FireServer(payload)
		end)
	end
	return true
end

return table.freeze({
	ServerAsync = serverAsync,
	ClientAsync = clientAsync,
})
