--!strict

local Players = game:GetService("Players")
local ReplicatedStorage = game:GetService("ReplicatedStorage")
local RunService = game:GetService("RunService")
local StudioTestService = require(script.Parent.Parent.TestService)

-- Checks the ordering the runtime specification leans on: that a handler connected before a
-- remote is parented sees every call, what a handler sees after its remote is destroyed, and
-- what the server sees from a player who is leaving.

local EARLY_PREFIX = "BenchProbeEarly"
local DESTROY_NAME = "BenchProbeDestroy"
local LEAVE_NAME = "BenchProbeLeave"
local CALLS_PER_TRIAL = 20
local EARLY_TRIALS = 10
local LATE_TRIALS = 5
local LATE_CONNECT_SECONDS = 0.5
local SETTLE_SECONDS = 1
local STREAM_PER_FRAME = 2
local WAIT_SECONDS = 30

type Counts = { Reliable: { number }, Unreliable: { number } }
type Pair = { Reliable: number, Unreliable: number }

local function createPair(name: string): (Folder, RemoteEvent, UnreliableRemoteEvent)
	local folder = Instance.new("Folder")
	folder.Name = name
	local reliable = Instance.new("RemoteEvent")
	reliable.Name = "Reliable"
	reliable.Parent = folder
	local unreliable = Instance.new("UnreliableRemoteEvent")
	unreliable.Name = "Unreliable"
	unreliable.Parent = folder
	return folder, reliable, unreliable
end

-- Each trial makes a fresh pair of remotes that the client fires at the moment it sees them.
-- With `lateSeconds`, the handlers are connected that long after parenting instead of before.
local function earlyTrialsAsync(
	player: Player,
	trials: number,
	tag: string,
	lateSeconds: number?
): Counts
	local counts: Counts = { Reliable = {}, Unreliable = {} }
	for trial = 1, trials do
		local folder, reliable, unreliable = createPair(`{EARLY_PREFIX}{tag}{trial}`)
		local reliableCount = 0
		local unreliableCount = 0
		local function connect()
			reliable.OnServerEvent:Connect(function(sender: Player)
				if sender == player then
					reliableCount += 1
				end
			end)
			unreliable.OnServerEvent:Connect(function(sender: Player)
				if sender == player then
					unreliableCount += 1
				end
			end)
		end

		if lateSeconds then
			folder.Parent = ReplicatedStorage
			task.wait(lateSeconds)
			connect()
		else
			connect()
			folder.Parent = ReplicatedStorage
		end

		task.wait(SETTLE_SECONDS)
		table.insert(counts.Reliable, reliableCount)
		table.insert(counts.Unreliable, unreliableCount)
		folder:Destroy()
	end
	return counts
end

-- Counts the calls from `player` on both remotes, split by whether `isAfter` held when each
-- was handled.
local function countCalls(
	player: Player,
	reliable: RemoteEvent,
	unreliable: UnreliableRemoteEvent,
	isAfter: () -> boolean
): (Pair, Pair)
	local before: Pair = { Reliable = 0, Unreliable = 0 }
	local after: Pair = { Reliable = 0, Unreliable = 0 }
	reliable.OnServerEvent:Connect(function(sender: Player)
		if sender == player then
			local counts = if isAfter() then after else before
			counts.Reliable += 1
		end
	end)
	unreliable.OnServerEvent:Connect(function(sender: Player)
		if sender == player then
			local counts = if isAfter() then after else before
			counts.Unreliable += 1
		end
	end)
	return before, after
end

local function destroyAsync(player: Player, requestAsync: (step: string) -> any): { [string]: any }
	local folder, reliable, unreliable = createPair(DESTROY_NAME)
	local destroyed = false
	local before, after = countCalls(player, reliable, unreliable, function()
		return destroyed
	end)
	folder.Parent = ReplicatedStorage

	requestAsync("StreamDestroy")
	task.wait(SETTLE_SECONDS)
	-- Destroyed from Heartbeat, the same place a game would call Destroy from.
	RunService.Heartbeat:Once(function()
		destroyed = true
		reliable:Destroy()
		unreliable:Destroy()
	end)
	task.wait(SETTLE_SECONDS)
	requestAsync("StopStream")
	folder:Destroy()
	return { HandledBeforeDestroy = before, HandledAfterDestroy = after }
end

local function leaveAsync(player: Player, requestAsync: (step: string) -> any): { [string]: any }
	local folder, reliable, unreliable = createPair(LEAVE_NAME)
	local removing = false
	local inPlayersWhenRemoving: boolean? = nil
	local sendAfterLeaveError: string? = nil

	local before, after = countCalls(player, reliable, unreliable, function()
		return removing
	end)
	local connection = Players.PlayerRemoving:Connect(function(leaving: Player)
		if leaving == player then
			removing = true
			inPlayersWhenRemoving = leaving:IsDescendantOf(Players)
		end
	end)
	folder.Parent = ReplicatedStorage

	requestAsync("StreamLeave")
	task.wait(SETTLE_SECONDS)
	requestAsync("Leave")

	local deadline = os.clock() + WAIT_SECONDS
	while not removing and os.clock() < deadline do
		task.wait()
	end
	task.wait(SETTLE_SECONDS)

	-- Shows only whether sending to a player who has left throws.
	local ok, problem = pcall(function()
		reliable:FireClient(player, 0)
		unreliable:FireClient(player, 0)
	end)
	if not ok then
		sendAfterLeaveError = tostring(problem)
	end

	connection:Disconnect()
	folder:Destroy()
	return {
		PlayerRemovingFired = removing,
		HandledBeforeRemoving = before,
		HandledAfterRemoving = after,
		InPlayersDuringRemoving = inPlayersWhenRemoving,
		SendAfterLeaveError = sendAfterLeaveError,
	}
end

-- Server half. The leave check comes last because it disconnects the client.
local function serverAsync(player: Player, requestAsync: (step: string) -> any): { [string]: any }
	requestAsync("Arm")
	local early = earlyTrialsAsync(player, EARLY_TRIALS, "Before", nil)
	local late = earlyTrialsAsync(player, LATE_TRIALS, "After", LATE_CONNECT_SECONDS)
	requestAsync("Disarm")

	return {
		CallsPerTrial = CALLS_PER_TRIAL,
		StreamPerFrame = STREAM_PER_FRAME,
		ConnectedBeforeParenting = early,
		ConnectedAfterParenting = late,
		Destroy = destroyAsync(player, requestAsync),
		Leave = leaveAsync(player, requestAsync),
	}
end

local armed: RBXScriptConnection? = nil
local stream: RBXScriptConnection? = nil

local function fireEarly(folder: Instance)
	local reliable = folder:WaitForChild("Reliable", WAIT_SECONDS) :: RemoteEvent
	local unreliable = folder:WaitForChild("Unreliable", WAIT_SECONDS) :: UnreliableRemoteEvent
	for call = 1, CALLS_PER_TRIAL do
		reliable:FireServer(call)
		unreliable:FireServer(call)
	end
end

local function startStream(name: string)
	local folder = ReplicatedStorage:WaitForChild(name, WAIT_SECONDS)
	assert(folder, "probe remotes did not replicate")
	local reliable = folder:WaitForChild("Reliable", WAIT_SECONDS) :: RemoteEvent
	local unreliable = folder:WaitForChild("Unreliable", WAIT_SECONDS) :: UnreliableRemoteEvent
	stream = RunService.Heartbeat:Connect(function()
		for _ = 1, STREAM_PER_FRAME do
			-- The remotes are destroyed or the client disconnected partway through.
			pcall(reliable.FireServer, reliable, 0)
			pcall(unreliable.FireServer, unreliable, 0)
		end
	end)
end

-- Client half, one step at a time.
local function clientAsync(step: string): any
	if step == "Arm" then
		armed = ReplicatedStorage.ChildAdded:Connect(function(child: Instance)
			if string.sub(child.Name, 1, #EARLY_PREFIX) == EARLY_PREFIX then
				fireEarly(child)
			end
		end)
	elseif step == "Disarm" then
		if armed then
			armed:Disconnect()
			armed = nil
		end
	elseif step == "StreamDestroy" then
		startStream(DESTROY_NAME)
	elseif step == "StreamLeave" then
		startStream(LEAVE_NAME)
	elseif step == "StopStream" then
		if stream then
			stream:Disconnect()
			stream = nil
		end
	elseif step == "Leave" then
		task.defer(function()
			if StudioTestService and StudioTestService:CanLeaveTest() then
				StudioTestService:LeaveTest()
			end
		end)
	end
	return true
end

return table.freeze({
	ServerAsync = serverAsync,
	ClientAsync = clientAsync,
})
