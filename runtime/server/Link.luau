--!strict
-- What the server's transport asks of the engine: the remotes, the players, the frame and
-- the clock. Nothing else in the generated server touches the engine. A test build has
-- another module in this place, which carries packets in memory.

local Players = game:GetService("Players")
local ReplicatedStorage = game:GetService("ReplicatedStorage")
local RunService = game:GetService("RunService")

export type Connection = RBXScriptConnection
export type Scope = Folder
export type Reliable = RemoteEvent
export type Unreliable = UnreliableRemoteEvent

-- Makes the scope's folder and remotes. Clients do not see them until `Publish`.
local function open(name: string, withUnreliable: boolean): (Scope, Reliable, Unreliable?)
	if ReplicatedStorage:FindFirstChild(name) then
		error(`ReplicatedStorage already has a child named "{name}"`, 0)
	end
	local scope = Instance.new("Folder")
	scope.Name = name
	-- A place saved while the game runs must not keep the folder: the next server would
	-- find the name taken.
	scope.Archivable = false

	local reliable = Instance.new("RemoteEvent")
	reliable.Name = "Reliable"
	reliable.Parent = scope

	local unreliable: Unreliable? = nil
	if withUnreliable then
		local remote = Instance.new("UnreliableRemoteEvent")
		remote.Name = "Unreliable"
		remote.Parent = scope
		unreliable = remote
	end
	return scope, reliable, unreliable
end

local function publish(scope: Scope)
	scope.Parent = ReplicatedStorage
end

local function close(scope: Scope)
	scope:Destroy()
end

local function isPlayer(value: unknown): boolean
	return typeof(value) == "Instance" and (value :: Instance):IsA("Player")
end

local function getPlayers(): { Player }
	return Players:GetPlayers()
end

return table.freeze({
	Clock = os.clock,
	Open = open,
	Publish = publish,
	Close = close,
	IsPlayer = isPlayer,
	Players = getPlayers,
	PlayerAdded = Players.PlayerAdded,
	PlayerRemoving = Players.PlayerRemoving,
	Heartbeat = RunService.Heartbeat,
})
