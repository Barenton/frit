--!strict
-- The test build's link between the generated server and client. Both run in one Luau VM
-- and their packets wait here, in memory, until `Step` delivers them. The transports,
-- codecs and limits are the generated ones. Only the engine is absent: there are no
-- remotes, one player with a client, players a test speaks for itself, and a clock that
-- moves when a test says so.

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
-- A player with no client of the test build's. The test sends its packets and is handed
-- what the server sends it.
export type Joined = {
	Player: Player,
	Send: (packet: buffer, references: any?) -> (),
	SendUnreliable: (packet: buffer) -> (),
	Leave: () -> (),
}
type Received = (packet: buffer, reliable: boolean, references: any?) -> ()

type Channel = {
	Server: ServerRemote,
	Client: ClientRemote,
	-- Hands the server a packet, as its remote's OnServerEvent would.
	ToServer: (from: Player, ...any) -> (),
}
type Waiter = { Scope: string, Unreliable: boolean, Found: (remote: any) -> () }

-- Left open, so that a test can add what the code under test reads from a player.
local player = ({ Name = "Player1", UserId = 1 } :: any) :: Player

local nowSeconds = 0
local timers: { Timer } = {}
-- What is on its way to the other side: packets, and notices that a scope appeared or
-- went away.
-- Each returns whether it reached anyone.
local packets: { () -> boolean } = {}
local notices: { () -> boolean } = {}
local inGame = true

-- The players a test joined that are in the game, in the order they joined, and what each is
-- handed. `known` also has those that left while something refers to them, which are still players.
local joined: { Player } = {}
local receivers: { [Player]: Received } = {}
local known: { [Player]: boolean } = setmetatable({}, { __mode = "k" }) :: any
local lastNumber = 1

-- What the server opened, and whether clients can see it yet.
local opened: Scope? = nil
local published = false
local reliable: Channel? = nil
local unreliable: Channel? = nil

-- What the client found.
local clientScope: Scope? = nil
local waiters: { Waiter } = {}
local onLost: (() -> ())? = nil

-- What has been thrown since the last frame ended by code the frame goes on after.
local failures: { string } = {}
local inFrame = false
local NESTED_FRAME = "Step and Settle cannot run inside a frame, as from a listener"

-- Whether an error is that of a frame refused inside another, and not one that quotes it. Lune
-- gives an error from another thread a prefix and a traceback.
local function isRefusal(problem: unknown): boolean
	local text = tostring(problem)
	local wrapped = `runtime error: {NESTED_FRAME}\nstack traceback:\n`
	if string.sub(text, 1, #wrapped) ~= wrapped then
		return text == NESTED_FRAME
	end
	-- The lines of a traceback are indented, and one that a test added is not.
	return string.find(string.sub(text, #wrapped), "\n[^\t]") == nil
end

-- An error with where it was thrown. That of a refused frame was kept with where it was run
-- from, and stays as it is for `keepFailure` to know it by.
local function traced(problem: unknown): string
	return if isRefusal(problem) then NESTED_FRAME else debug.traceback(tostring(problem), 2)
end

local function tracedIn(thread: thread, problem: unknown): string
	return if isRefusal(problem) then NESTED_FRAME else debug.traceback(thread, tostring(problem))
end

local function resume(thread: thread, ...: any)
	local ok, problem = coroutine.resume(thread, ...)
	if not ok then
		error(tracedIn(thread, problem), 0)
	end
end

-- Keeps an error for the frame to throw when it is over, unless it is one that was kept when the
-- frame was refused.
local function keepFailure(problem: string)
	if #failures == 0 or problem ~= NESTED_FRAME then
		table.insert(failures, problem)
	end
end

-- Resumes a caller of the client's. The engine's scheduler keeps a thread's error from the
-- code that resumed it, and so does this: the transport goes on, and the frame throws the
-- error when it is over.
local function resumeCaller(thread: thread, ...: any)
	local ok, problem = coroutine.resume(thread, ...)
	if not ok then
		keepFailure(tracedIn(thread, problem))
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

-- A remote call copies what it carries, so a packet never shares memory with its sender. The
-- instances in `references` stay the same ones, in a list of the packet's own.
local function copy(packet: buffer, references: any): (buffer, any)
	local size = buffer.len(packet)
	local copied = buffer.create(size)
	buffer.copy(copied, 0, packet, 0, size)
	if type(references) ~= "table" then
		return copied, references
	end
	-- Not a clone, which would have the list's metatable and could hold its values weakly.
	local list = {}
	for key, value in next, references do
		rawset(list, key, value)
	end
	return copied, list
end

local function newChannel(isReliable: boolean): Channel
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
		if recipient ~= player and not known[recipient] then
			error("not a player of the test build's", 2)
		end
		local sent, instances = copy(packet, references)
		if recipient ~= player then
			table.insert(packets, function()
				local receive = receivers[recipient]
				if not receive or not (reliable == channel or unreliable == channel) then
					return false
				end
				-- Called here and not in a thread of its own, so that one that yields yields the
				-- frame, and whoever resumes that goes on with both.
				local ok, problem = xpcall(receive :: any, traced, sent, isReliable, instances)
				if not ok then
					keepFailure(problem)
				end
				return true
			end)
			return
		end
		table.insert(packets, function()
			if not arrives() then
				return false
			end
			if instances == nil then
				fireClientEvent(sent)
			else
				fireClientEvent(sent, instances)
			end
			return true
		end)
	end
	function server.FireAllClients(self: ServerRemote, packet: buffer, references: any)
		self:FireClient(player, packet, references)
		for _, other in joined do
			self:FireClient(other, packet, references)
		end
	end
	function client.FireServer(_self: ClientRemote, packet: buffer, references: any)
		local sent, instances = copy(packet, references)
		table.insert(packets, function()
			if not arrives() then
				return false
			end
			if instances == nil then
				fireServerEvent(player, sent)
			else
				fireServerEvent(player, sent, instances)
			end
			return true
		end)
	end
	channel = { Server = server, Client = client, ToServer = fireServerEvent }
	return channel
end

local playerAdded, firePlayerAdded = newSignal()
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
	local first = newChannel(true)
	local second = if withUnreliable then newChannel(false) else nil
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
		return true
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
		return true
	end)
end

local function isPlayer(value: unknown): boolean
	return (value :: any) == player or known[value :: any] ~= nil
end

local function getPlayers(): { Player }
	local players: { Player } = if inGame then { player } else {}
	return table.move(joined, 1, #joined, #players + 1, players)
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

-- Delivers what was waiting when it was called, and not what that sets off. Returns how many
-- of them reached anyone.
local function deliver(waiting: { () -> boolean }): number
	local count = 0
	for _ = 1, #waiting do
		local arrive = table.remove(waiting, 1) :: () -> boolean
		if arrive() then
			count += 1
		end
	end
	return count
end

local function runFrame(seconds: number): (number, number)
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
	return delivered, noticed
end

-- One frame: moves the clock on by `seconds`, runs the timers that are due, lets both
-- sides flush, and delivers what was waiting. Returns how many packets arrived, and how
-- many notices. What the frame's listeners send in answer waits for the next one.
--
-- A frame cannot run inside another, from a listener, a callback or a timer. The engine
-- hands a side one packet at a time and never from inside a script's call, and a transport
-- is written for that: a packet received while another is being delivered would take the
-- place of what is left of it.
local function frame(seconds: number): (number, number)
	if inFrame then
		table.insert(failures, debug.traceback(NESTED_FRAME, 2))
		error(NESTED_FRAME, 0)
	end
	inFrame = true
	local ran, delivered, noticed = xpcall(runFrame, traced, seconds)
	inFrame = false
	if not ran then
		keepFailure(tostring(delivered))
	end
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

-- Sends what a client of `from` would, to arrive in the next frame while it is still in the
-- game and the channel is still open.
local function sendFrom(from: Player, channel: Channel?, packet: buffer, references: any?)
	if not channel then
		error("the server has no remote of that kind open", 3)
	end
	local sent, instances = copy(packet, references)
	table.insert(packets, function()
		if not receivers[from] or not (reliable == channel or unreliable == channel) then
			return false
		end
		if instances == nil then
			channel.ToServer(from, sent)
		else
			channel.ToServer(from, sent, instances)
		end
		return true
	end)
end

-- Brings in a player that the test speaks for. `receive` is called with each packet the
-- server sends it, in the frame the packet arrives.
local function addPlayer(receive: Received): Joined
	lastNumber += 1
	local joining = ({ Name = `Player{lastNumber}`, UserId = lastNumber } :: any) :: Player
	table.insert(joined, joining)
	receivers[joining] = receive
	known[joining] = true
	firePlayerAdded(joining)
	local handle: Joined = {
		Player = joining,
		Send = function(packet: buffer, references: any?)
			sendFrom(joining, reliable, packet, references)
		end,
		SendUnreliable = function(packet: buffer)
			sendFrom(joining, unreliable, packet, nil)
		end,
		Leave = function()
			local index = table.find(joined, joining)
			if index then
				table.remove(joined, index)
				receivers[joining] = nil
				firePlayerRemoving(joining)
			end
		end,
	}
	return handle
end

return table.freeze({
	Player = player,
	Step = step,
	Settle = settle,
	Spawn = spawn,
	Leave = leave,
	AddPlayer = addPlayer,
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
