--!strict
-- What the client's transport asks of the engine: the remotes the server made, the frame,
-- timers and the clock. Nothing else in the generated client touches the engine. A test
-- build has another module in this place, which carries packets in memory.

local ReplicatedStorage = game:GetService("ReplicatedStorage")
local RunService = game:GetService("RunService")

export type Connection = RBXScriptConnection
export type Reliable = RemoteEvent
export type Unreliable = UnreliableRemoteEvent
export type Timer = thread

local folder: Instance? = nil
local remotes: { Instance } = {}
local waiting: { RBXScriptConnection } = {}
local watching: { RBXScriptConnection } = {}
local onLost: (() -> ())? = nil
-- Changes when waiting stops, so that a child seen afterwards is ignored.
local generation = 0

-- The scope and the remotes that were found are the only ones the transport uses.
local function inPlace(): boolean
	local scope = folder
	if not scope or scope.Parent ~= ReplicatedStorage then
		return false
	end
	for _, remote in remotes do
		if remote.Parent ~= scope then
			return false
		end
	end
	return true
end

local function onMoved()
	local lost = onLost
	if lost and not inPlace() then
		lost()
	end
end

-- Calls `found` with the child of that name once it exists, or `invalid` when a child
-- with the name has another class.
local function awaitChild(
	parent: Instance,
	name: string,
	className: string,
	found: (child: Instance) -> (),
	invalid: () -> ()
)
	local function accept(child: Instance)
		if child:IsA(className) then
			found(child)
		else
			invalid()
		end
	end

	local existing = parent:FindFirstChild(name)
	if existing then
		accept(existing)
		return
	end
	local current = generation
	local connection: RBXScriptConnection
	connection = parent.ChildAdded:Connect(function(child: Instance)
		-- With deferred events the child can be gone again by the time this runs.
		if child.Name ~= name or child.Parent ~= parent or generation ~= current then
			return
		end
		connection:Disconnect()
		accept(child)
	end)
	table.insert(waiting, connection)
end

local function awaitRemote(
	scopeName: string,
	name: string,
	className: string,
	found: (remote: Instance) -> (),
	invalid: () -> ()
)
	local function within(scope: Instance)
		awaitChild(scope, name, className, function(remote: Instance)
			table.insert(remotes, remote)
			table.insert(watching, remote.AncestryChanged:Connect(onMoved))
			found(remote)
		end, invalid)
	end
	local scope = folder
	if scope then
		within(scope)
		return
	end
	awaitChild(ReplicatedStorage, scopeName, "Folder", function(child: Instance)
		folder = child
		table.insert(watching, child.AncestryChanged:Connect(onMoved))
		within(child)
	end, invalid)
end

-- Calls `found` with the scope's reliable remote once the server has made it, or
-- `invalid` when something else has its name or the scope's.
local function awaitReliable(scopeName: string, found: (remote: Reliable) -> (), invalid: () -> ())
	awaitRemote(scopeName, "Reliable", "RemoteEvent", found :: any, invalid)
end

local function awaitUnreliable(
	scopeName: string,
	found: (remote: Unreliable) -> (),
	invalid: () -> ()
)
	awaitRemote(scopeName, "Unreliable", "UnreliableRemoteEvent", found :: any, invalid)
end

-- `lost` is called when the scope or a remote that was found leaves its place.
local function setOnLost(lost: () -> ())
	onLost = lost
end

local function stopWaiting()
	generation += 1
	for _, connection in waiting do
		connection:Disconnect()
	end
	table.clear(waiting)
end

local function close()
	stopWaiting()
	for _, connection in watching do
		connection:Disconnect()
	end
	table.clear(watching)
	table.clear(remotes)
	folder = nil
	onLost = nil
end

-- Stops a timer that has not run. One that is running now, or has run, is left alone.
local function cancel(timer: Timer)
	if timer ~= coroutine.running() and coroutine.status(timer) == "suspended" then
		task.cancel(timer)
	end
end

return table.freeze({
	Clock = os.clock,
	Delay = task.delay,
	Cancel = cancel,
	Resume = task.spawn,
	Heartbeat = RunService.Heartbeat,
	AwaitReliable = awaitReliable,
	AwaitUnreliable = awaitUnreliable,
	InPlace = inPlace,
	OnLost = setOnLost,
	StopWaiting = stopWaiting,
	Close = close,
})
