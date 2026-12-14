--!strict

local ReplicatedStorage = game:GetService("ReplicatedStorage")

-- Finds how large a buffer can be and still arrive through an UnreliableRemoteEvent. The engine
-- drops payloads over its limit after its own encoding, so the answer depends on what the
-- buffer holds.

export type Tally = { [string]: { [string]: number } }
-- The first three fields describe the fine sweep, where every size is tried.
export type Finding = {
	LargestAlwaysDelivered: number,
	SmallestNeverDelivered: number,
	-- Sizes that arrived some of the time.
	Partial: { number },
	-- Sizes below the fine sweep that did not always arrive.
	SmallNotAlwaysDelivered: { number },
	-- Sizes well over the limit, and how many of each arrived.
	Oversized: { [string]: number },
}

local FOLDER_NAME = "BenchProbeUnreliable"
local CONTENTS = { "Zeros", "Random", "Counter" }
-- Below the fine sweep, every COARSE_STEP bytes from nothing.
local COARSE_STEP = 16
local FINE_FIRST = 880
local FINE_LAST = 1010
local OVERSIZED = { 1100, 1500, 2000, 4000, 8000, 16000 }
local REPEATS = 5
-- Four calls every fiftieth of a second, well under the engine's own limit on remote calls.
local BATCH = 4
local BATCH_SECONDS = 1 / 50
local SEED = 20261215
local WAIT_SECONDS = 30

local function sizes(): { number }
	local list: { number } = {}
	for size = 0, FINE_FIRST - 1, COARSE_STEP do
		table.insert(list, size)
	end
	for size = FINE_FIRST, FINE_LAST do
		table.insert(list, size)
	end
	table.move(OVERSIZED, 1, #OVERSIZED, #list + 1, list)
	return list
end

local function fill(content: string, size: number, random: Random): buffer
	local payload = buffer.create(size)
	if content == "Random" then
		for offset = 0, size - 1 do
			buffer.writeu8(payload, offset, random:NextInteger(0, 255))
		end
	elseif content == "Counter" then
		for offset = 0, size - 1 do
			buffer.writeu8(payload, offset, offset % 256)
		end
	end
	return payload
end

-- Sends every size of every content REPEATS times, slowly enough that the engine's throttle
-- is not what drops them.
local function sendAllAsync(fire: (content: string, payload: buffer) -> ())
	local random = Random.new(SEED)
	local sent = 0
	for _ = 1, REPEATS do
		for _, size in sizes() do
			for _, content in CONTENTS do
				fire(content, fill(content, size, random))
				sent += 1
				if sent % BATCH == 0 then
					task.wait(BATCH_SECONDS)
				end
			end
		end
	end
	task.wait(1)
end

local function listen(connect: (content: string, onPayload: (payload: buffer) -> ()) -> ()): Tally
	local tally: Tally = {}
	for _, content in CONTENTS do
		local counts: { [string]: number } = {}
		tally[content] = counts
		connect(content, function(payload: buffer)
			local key = tostring(buffer.len(payload))
			counts[key] = (counts[key] or 0) + 1
		end)
	end
	return tally
end

local function findingsOf(tally: Tally): { [string]: Finding }
	local findings: { [string]: Finding } = {}
	for _, content in CONTENTS do
		local counts = tally[content] or {}
		local finding: Finding = {
			LargestAlwaysDelivered = 0,
			SmallestNeverDelivered = 0,
			Partial = {},
			SmallNotAlwaysDelivered = {},
			Oversized = {},
		}
		for size = 0, FINE_FIRST - 1, COARSE_STEP do
			if (counts[tostring(size)] or 0) ~= REPEATS then
				table.insert(finding.SmallNotAlwaysDelivered, size)
			end
		end
		for size = FINE_FIRST, FINE_LAST do
			local count = counts[tostring(size)] or 0
			if count == REPEATS then
				finding.LargestAlwaysDelivered = size
			elseif count == 0 then
				if finding.SmallestNeverDelivered == 0 then
					finding.SmallestNeverDelivered = size
				end
			else
				table.insert(finding.Partial, size)
			end
		end
		for _, size in OVERSIZED do
			finding.Oversized[tostring(size)] = counts[tostring(size)] or 0
		end
		findings[content] = finding
	end
	return findings
end

local function createRemotes(): Folder
	local folder = Instance.new("Folder")
	folder.Name = FOLDER_NAME
	for _, content in CONTENTS do
		local remote = Instance.new("UnreliableRemoteEvent")
		remote.Name = content
		remote.Parent = folder
	end
	folder.Parent = ReplicatedStorage
	return folder
end

local function remoteOf(folder: Instance, content: string): UnreliableRemoteEvent
	return folder:FindFirstChild(content) :: UnreliableRemoteEvent
end

-- Server half. `requestAsync` runs a step on the client and returns its answer.
local function serverAsync(player: Player, requestAsync: (step: string) -> any): { [string]: any }
	local folder = createRemotes()
	local fromClient = listen(function(content: string, onPayload: (payload: buffer) -> ())
		remoteOf(folder, content).OnServerEvent:Connect(function(sender: Player, payload: buffer)
			if sender == player then
				onPayload(payload)
			end
		end)
	end)

	requestAsync("Send")
	requestAsync("Listen")
	sendAllAsync(function(content: string, payload: buffer)
		remoteOf(folder, content):FireClient(player, payload)
	end)
	local toClient = requestAsync("Report") :: Tally

	folder:Destroy()
	return {
		Repeats = REPEATS,
		CoarseStep = COARSE_STEP,
		FineFirst = FINE_FIRST,
		FineLast = FINE_LAST,
		ClientToServer = findingsOf(fromClient),
		ServerToClient = findingsOf(toClient),
	}
end

local clientTally: Tally? = nil

-- Client half, one step at a time.
local function clientAsync(step: string): any
	local folder = ReplicatedStorage:WaitForChild(FOLDER_NAME, WAIT_SECONDS)
	assert(folder, "probe remotes did not replicate")
	for _, content in CONTENTS do
		assert(folder:WaitForChild(content, WAIT_SECONDS), "probe remote did not replicate")
	end

	if step == "Send" then
		sendAllAsync(function(content: string, payload: buffer)
			remoteOf(folder, content):FireServer(payload)
		end)
	elseif step == "Listen" then
		clientTally = listen(function(content: string, onPayload: (payload: buffer) -> ())
			remoteOf(folder, content).OnClientEvent:Connect(onPayload)
		end)
	elseif step == "Report" then
		return clientTally
	end
	return true
end

return table.freeze({
	ServerAsync = serverAsync,
	ClientAsync = clientAsync,
})
