--!strict
-- The test build's link between the generated server and client. Both run in one Luau VM
-- and their packets wait here, in memory, until `Step` delivers them. The transports,
-- codecs and limits are the generated ones. Only the engine is absent: there are no
-- remotes, one player, and a clock that moves when a test says so.

export type Connection = { Connected: boolean, Disconnect: (self: Connection) -> () }
export type Signal = {
	Connect: (self: Signal, callback: (...any) -> ()) -> Connection,
}
export type Scope = { Name: string }
export type ServerRemote = {
	OnServerEvent: Signal,
	FireClient: (self: ServerRemote, recipient: Player, packet: buffer, references: any) -> (),
	FireAllClients: (self: ServerRemote, packet: buffer, references: any) -> (),
}
export type ClientRemote = {
	OnClientEvent: Signal,
	FireServer: (self: ClientRemote, packet: buffer, references: any) -> (),
}
export type Timer = {
	At: number,
	Callback: (...any) -> (),
	Arguments: { [number]: any, n: number },
	Pending: boolean,
}
-- What a spawned function returned, once it has: `n` is 0 until then.
export type Results = { [number]: any, n: number }

type Channel = { Server: ServerRemote, Client: ClientRemote }
type Waiter = { Scope: string, Unreliable: boolean, Found: (remote: any) -> () }

-- Left open, so that a test can add what the code under test reads from a player.
local player = ({ Name = "Player1", UserId = 1 } :: any) :: Player

local nowSeconds = 0
local timers: { Timer } = {}
-- What is on its way to the other side: packets, and notices that a scope appeared or
-- went away.
local packets: { () -> () } = {}
local notices: { () -> () } = {}
local inGame = true

-- What the server opened, and whether clients can see it yet.
local opened: Scope? = nil
local published = false
local reliable: Channel? = nil
local unreliable: Channel? = nil

-- What the client found.
local clientScope: Scope? = nil
local waiters: { Waiter } = {}
local onLost: (() -> ())? = nil

-- What threads that a transport resumed have thrown since the last frame ended.
local failures: { string } = {}

local function resume(thread: thread, ...: any)
	local ok, problem = coroutine.resume(thread, ...)
	if not ok then
		error(debug.traceback(thread, tostring(problem)), 0)
	end
end

-- Resumes a caller of the client's. The engine's scheduler keeps a thread's error from the
-- code that resumed it, and so does this: the transport goes on, and the frame throws the
-- error when it is over.
local function resumeCaller(thread: thread, ...: any)
	local ok, problem = coroutine.resume(thread, ...)
	if not ok then
		table.insert(failures, debug.traceback(thread, tostring(problem)))
	end
end

local function newSignal(): (Signal, (...any) -> ())
	local callbacks: { { Connection: Connection, Callback: (...any) -> () } } = {}
	local signal = {}
	function signal.Connect(_self: Signal, callback: (...any) -> ()): Connection
		local connection = { Connected = true }
		function connection.Disconnect(self: Connection)
			self.Connected = false
		end
		table.insert(callbacks, { Connection = connection, Callback = callback })
		return connection
	end
	local function fire(...: any)
		for index = #callbacks, 1, -1 do
			if not callbacks[index].Connection.Connected then
				table.remove(callbacks, index)
			end
		end
		for _, entry in table.clone(callbacks) do
			if entry.Connection.Connected then
				entry.Callback(...)
			end
		end
	end
	return signal, fire
end

-- A remote call copies what it carries, so a packet never shares memory with its sender.
local function copy(packet: buffer): buffer
	local size = buffer.len(packet)
	local copied = buffer.create(size)
	buffer.copy(copied, 0, packet, 0, size)
	return copied
end

local function newChannel(): Channel
	local onServerEvent, fireServerEvent = newSignal()
	local onClientEvent, fireClientEvent = newSignal()
	local channel: Channel
	local server = { OnServerEvent = onServerEvent }
	local client = { OnClientEvent = onClientEvent }

	-- A packet reaches the other side only while the channel it was sent on is still the
	-- one that is open and the player is still in the game.
	local function arrives(): boolean
		return inGame and (reliable == channel or unreliable == channel)
	end
	function server.FireClient(
		_self: ServerRemote,
		recipient: Player,
		packet: buffer,
		references: any
	)
		if recipient ~= player then
			error("the test build has one player, `Memory.Player`", 2)
		end
		local sent = copy(packet)
		table.insert(packets, function()
			if arrives() then
				if references == nil then
					fireClientEvent(sent)
				else
					fireClientEvent(sent, references)
				end
			end
		end)
	end
	function server.FireAllClients(self: ServerRemote, packet: buffer, references: any)
		self:FireClient(player, packet, references)
	end
	function client.FireServer(_self: ClientRemote, packet: buffer, references: any)
		local sent = copy(packet)
		table.insert(packets, function()
			if arrives() then
				if references == nil then
					fireServerEvent(player, sent)
				else
					fireServerEvent(player, sent, references)
				end
			end
		end)
	end
	channel = { Server = server, Client = client }
	return channel
end

local playerAdded = newSignal()
local playerRemoving, firePlayerRemoving = newSignal()
local serverHeartbeat, fireServerHeartbeat = newSignal()
local clientHeartbeat, fireClientHeartbeat = newSignal()

local function clock(): number
	return nowSeconds
end

local function open(name: string, withUnreliable: boolean): (Scope, ServerRemote, ServerRemote?)
	if opened then
		error(`the scope "{opened.Name}" is already open`, 0)
	end
	local scope = { Name = name }
	local first = newChannel()
	local second = if withUnreliable then newChannel() else nil
	opened = scope
	published = false
	reliable = first
	unreliable = second
	return scope, first.Server, if second then second.Server else nil
end

local function give(waiter: Waiter)
	clientScope = opened
	local channel = if waiter.Unreliable then unreliable else reliable
	if channel then
		waiter.Found(channel.Client)
	end
end

local function visible(scopeName: string): boolean
	return published and opened ~= nil and opened.Name == scopeName
end

local function publish(scope: Scope)
	if opened ~= scope then
		return
	end
	published = true
	-- The client learns of the scope a moment later, as it would by replication.
	table.insert(notices, function()
		for _, waiter in table.clone(waiters) do
			local index = table.find(waiters, waiter)
			if index and visible(waiter.Scope) then
				table.remove(waiters, index)
				give(waiter)
			end
		end
	end)
end

local function closeScope(scope: Scope)
	if opened ~= scope then
		return
	end
	opened = nil
	published = false
	reliable = nil
	unreliable = nil
	table.insert(notices, function()
		local lost = onLost
		if lost and clientScope == scope then
			lost()
		end
	end)
end

local function isPlayer(value: unknown): boolean
	return (value :: any) == player
end

local function getPlayers(): { Player }
	return if inGame then { player } else {}
end

local function await(scopeName: string, isUnreliable: boolean, found: (remote: any) -> ())
	local waiter = { Scope = scopeName, Unreliable = isUnreliable, Found = found }
	if visible(scopeName) then
		give(waiter)
	else
		table.insert(waiters, waiter)
	end
end

local function awaitReliable(
	scopeName: string,
	found: (remote: ClientRemote) -> (),
	_invalid: () -> ()
)
	await(scopeName, false, found)
end

local function awaitUnreliable(
	scopeName: string,
	found: (remote: ClientRemote) -> (),
	_invalid: () -> ()
)
	await(scopeName, true, found)
end

local function inPlace(): boolean
	return clientScope ~= nil and clientScope == opened
end

local function setOnLost(lost: () -> ())
	onLost = lost
end

local function stopWaiting()
	table.clear(waiters)
end

local function closeClient()
	table.clear(waiters)
	clientScope = nil
	onLost = nil
end

local function delay(seconds: number, callback: (...any) -> (), ...: any): Timer
	local timer = {
		At = nowSeconds + seconds,
		Callback = callback,
		Arguments = table.pack(...),
		Pending = true,
	}
	table.insert(timers, timer)
	return timer
end

local function cancel(timer: Timer)
	timer.Pending = false
	local index = table.find(timers, timer)
	if index then
		table.remove(timers, index)
	end
end

-- The timer that is due first, and of those the one that was set first.
local function nextDue(): Timer?
	local due: Timer? = nil
	for _, timer in timers do
		if timer.At <= nowSeconds and (not due or timer.At < due.At) then
			due = timer
		end
	end
	return due
end

-- Delivers what was waiting when it was called, and not what that sets off.
local function deliver(waiting: { () -> () }): number
	local count = #waiting
	for _ = 1, count do
		local arrive = table.remove(waiting, 1) :: () -> ()
		arrive()
	end
	return count
end

-- One frame: moves the clock on by `seconds`, runs the timers that are due, lets both
-- sides flush, and delivers what was waiting. Returns how many packets that was, and how
-- many notices. What the frame's listeners send in answer waits for the next one.
local function frame(seconds: number): (number, number)
	nowSeconds += seconds
	local due = nextDue()
	while due do
		cancel(due)
		local arguments = due.Arguments
		resume(coroutine.create(due.Callback), table.unpack(arguments, 1, arguments.n))
		due = nextDue()
	end
	fireServerHeartbeat(seconds)
	fireClientHeartbeat(seconds)
	local noticed = deliver(notices)
	local delivered = deliver(packets)
	if #failures > 0 then
		local problem = table.concat(failures, "\n")
		table.clear(failures)
		error(problem, 0)
	end
	return delivered, noticed
end

local function step(seconds: number?): number
	return (frame(seconds or 0))
end

-- Runs frames without moving the clock until one passes with nothing to deliver. A side
-- only hands over what it queued at its next frame, so an empty queue is not the end.
local function settle()
	repeat
		local delivered, noticed = frame(0)
	until delivered == 0 and noticed == 0 and nextDue() == nil
end

-- Calls a function that may yield, such as `StartAsync` or `CallAsync`, and returns a
-- table that gets what it returns once it has returned.
local function spawn(callback: (...any) -> ...any, ...: any): Results
	local results: Results = { n = 0 }
	resume(
		coroutine.create(function(...: any)
			local returned = table.pack(callback(...))
			for index = 1, returned.n do
				results[index] = returned[index]
			end
			results.n = math.max(returned.n, 1)
		end),
		...
	)
	return results
end

-- Takes the player out of the game, as the server sees it when a client disconnects.
local function leave()
	if inGame then
		inGame = false
		firePlayerRemoving(player)
	end
end

return table.freeze({
	Player = player,
	Step = step,
	Settle = settle,
	Spawn = spawn,
	Leave = leave,
	Clock = clock,
	Server = table.freeze({
		Clock = clock,
		Open = open,
		Publish = publish,
		Close = closeScope,
		IsPlayer = isPlayer,
		Players = getPlayers,
		PlayerAdded = playerAdded,
		PlayerRemoving = playerRemoving,
		Heartbeat = serverHeartbeat,
	}),
	Client = table.freeze({
		Clock = clock,
		Delay = delay,
		Cancel = cancel,
		Resume = resumeCaller,
		Heartbeat = clientHeartbeat,
		AwaitReliable = awaitReliable,
		AwaitUnreliable = awaitUnreliable,
		InPlace = inPlace,
		OnLost = setOnLost,
		StopWaiting = stopWaiting,
		Close = closeClient,
	}),
})
