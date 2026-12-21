--!strict
-- What the test link does for a player with no client: it delivers what was sent as it was when
-- it was sent, goes on when what receives a packet throws, counts what arrived and lets go of a
-- player who left. `tests/headless.sh` builds the modules this requires and runs it.

local Memory = require("./net/Memory")
local Protocol = require("./net/shared/Protocol")
local Server = require("./net/server")

-- Lune's own instances, which pass the decoders' class checks.
local roblox = (require :: any)("@lune/roblox")

-- docs/spec/wire.md: a frame's header, the control messages and the hello's payload.
local FRAME_HEADER = 4
local HELLO = 0
local READY = 3
local HELLO_PAYLOAD = 17

local function expect(actual: any, expected: any, what: string)
	if actual ~= expected then
		error(`{what}: expected {expected}, got {actual}`, 2)
	end
end

local function count(text: string, part: string): number
	return #string.split(text, part) - 1
end

local function newFrame(id: number, payload: number): buffer
	local frame = buffer.create(FRAME_HEADER + payload)
	buffer.writeu16(frame, 0, id)
	buffer.writeu16(frame, 2, payload)
	return frame
end

-- A hello the server answers with a refusal, for a wire version it does not know.
local function refusedHello(): buffer
	return newFrame(HELLO, 1)
end

Server.Start()

-- Each packet arrives with the instances it was sent with, whatever became of the list.
local tailId = 0
for id, message in Protocol.Messages do
	if message.Name == "Wide.Tail" then
		tailId = id
	end
end
local tails: { string } = {}
Server.Wide.Tail.On(function(_player, a, _b, _c, part)
	table.insert(tails, `{a} {if part then part.Name else "none"}`)
end)
local sender = Memory.AddPlayer(function() end)
local hello = newFrame(HELLO, HELLO_PAYLOAD)
buffer.writeu8(hello, FRAME_HEADER, Protocol.WireVersion)
buffer.writestring(hello, FRAME_HEADER + 1, Protocol.Fingerprint, 16)
sender.Send(hello)
sender.Send(newFrame(READY, 0))
Memory.Settle()
expect(Server.IsReady(sender.Player), true, "the handshake")
local references: { Instance } = {}
local tail = newFrame(tailId, 7)
buffer.writeu8(tail, FRAME_HEADER + 6, 1)
for index, name in { "A", "B" } do
	local part = roblox.Instance.new("Part")
	part.Name = name
	references[1] = part
	buffer.writeu16(tail, FRAME_HEADER, index)
	sender.Send(tail, references)
end
table.clear(references)
Memory.Step()
expect(table.concat(tails, ", "), "1 A, 2 B", "the instances that arrived")

-- Whatever the list is, the packet has one of its own that holds them.
local function collect()
	local junk: { any } = table.create(10000)
	for _ = 1, 100 do
		for index = 1, 10000 do
			junk[index] = { index }
		end
	end
end
table.clear(tails)
for index, metatable in { { __mode = "v" }, { __metatable = false }, {} } :: { any } do
	coroutine.wrap(function()
		local part = roblox.Instance.new("Part")
		part.Name = `C{index}`
		buffer.writeu16(tail, FRAME_HEADER, index)
		local list: { [number]: Instance } = { part }
		if index == 3 then
			list[2 ^ 32] = part
		end
		sender.Send(tail, setmetatable(list :: any, metatable))
	end)()
end
collect()
Memory.Step()
expect(
	table.concat(tails, ", "),
	"1 C1, 2 C2, 3 C3",
	"the instances of a weak, a locked and a sparse list"
)
print("pass: a packet keeps the instances it was sent with")

-- What receives a packet throws. The packets behind it still arrive in that frame, which
-- throws each error once, and the next frame throws none of them.
local arrived = 0
local nesting = Memory.AddPlayer(function()
	Memory.Step()
end)
local failing = Memory.AddPlayer(function()
	error("the test's own")
end)
local last = Memory.AddPlayer(function()
	arrived += 1
end)
for _, joined in { nesting, failing, last } do
	joined.Send(refusedHello())
end
Memory.Step()
local ran, problem = pcall(Memory.Step :: any)
expect(ran, false, "the frame that packets were thrown over in")
expect(arrived, 1, "packets behind the ones that threw")
expect(count(tostring(problem), "cannot run inside a frame"), 1, "the refused frame's error")
expect(count(tostring(problem), "the test's own"), 1, "the other error")
expect(Memory.Step(), 0, "the frame after it")
print("pass: an error in what receives a packet leaves the other packets and frames alone")

-- An error of its own that quotes the refused frame's is not taken for it. The server answers a
-- player it refuses once, so these are others.
local failingToo = Memory.AddPlayer(function()
	error("the test's own")
end)
local quoting = Memory.AddPlayer(function()
	local _, refusal = pcall(Memory.Step :: any)
	error(`quoting: {refusal}`)
end)
local adding = Memory.AddPlayer(function()
	local _, refusal = pcall(Memory.Step :: any)
	error(`{refusal}\nand more`, 0)
end)
local wrapping = Memory.AddPlayer(function()
	local _, refusal = coroutine.resume(coroutine.create(Memory.Step :: any))
	error(`{refusal}\nand others`, 0)
end)
failingToo.Send(refusedHello())
quoting.Send(refusedHello())
adding.Send(refusedHello())
wrapping.Send(refusedHello())
Memory.Step()
ran, problem = pcall(Memory.Step :: any)
expect(ran, false, "the frame of an error that quotes another")
expect(count(tostring(problem), "the test's own"), 1, "the first error")
expect(count(tostring(problem), "quoting: "), 1, "the error that quotes the refused frame's")
expect(count(tostring(problem), "and more"), 1, "the error that adds to the refused frame's")
expect(count(tostring(problem), "and others"), 1, "the one that adds to its traceback")
expect(Memory.Step(), 0, "the frame after the quoting one")

-- What receives a packet can yield, which yields the frame. Both go on when it is resumed.
local resumed: { string } = {}
local yielding = Memory.AddPlayer(function()
	table.insert(resumed, coroutine.yield("waiting"))
	error("after a yield")
end)
local behind = Memory.AddPlayer(function()
	arrived += 1
end)
yielding.Send(refusedHello())
behind.Send(refusedHello())
Memory.Step()
arrived = 0
local stepping = coroutine.create(function()
	return pcall(Memory.Step :: any)
end)
local _, waiting = coroutine.resume(stepping)
expect(waiting, "waiting", "what the frame yielded")
expect(arrived, 0, "packets behind the one that waits")
_, ran, problem = coroutine.resume(stepping, "on")
expect(resumed[1], "on", "what the frame was resumed with")
expect(arrived, 1, "packets behind the one that waited")
expect(ran, false, "the frame that went on")
expect(count(tostring(problem), "after a yield"), 1, "the error after the yield")
print("pass: what receives a packet can yield, and is thrown for afterwards")

-- A timer that runs a frame ends the one it is in, which is thrown once as well.
Memory.Client.Delay(0, Memory.Step)
ran, problem = pcall(Memory.Step :: any)
expect(ran, false, "the frame whose timer ran another")
expect(count(tostring(problem), "cannot run inside a frame"), 1, "the timer's error")
expect(Memory.Step(), 0, "the frame after the timer's")
print("pass: a frame refused in a timer is thrown once")

-- A player who leaves is let go, with what it was to be handed, and its packet is not counted.
-- One leaves before its handshake and one after messages both ways, with one still queued.
local held: { [string]: any } = setmetatable({}, { __mode = "v" }) :: any
local function join(name: string): Memory.Joined
	local captured = { Name = name }
	local joined = Memory.AddPlayer(function()
		table.insert(captured, true)
	end)
	held[`{name}'s player`] = joined.Player
	held[`{name}'s handle`] = joined
	held[`what {name}'s function refers to`] = captured
	return joined
end
local function leave(joined: Memory.Joined)
	local before = #Memory.Server.Players()
	joined.Leave()
	joined.Leave()
	expect(#Memory.Server.Players(), before - 1, "players after one left")
	expect(Memory.Server.IsPlayer(joined.Player), true, "a player who left is still a player")
end
coroutine.wrap(function()
	local playing = join("playing")
	playing.Send(hello)
	playing.Send(newFrame(READY, 0))
	Memory.Settle()
	expect(Server.IsReady(playing.Player), true, "the handshake of the one who plays")
	playing.Send(tail)
	assert(Server.Wide.TailBack.Fire(playing.Player, 1, 2, 3, roblox.Instance.new("Part")))
	Memory.Settle()
	assert(Server.Wide.TailBack.Fire(playing.Player, 4, 5, 6, nil))
	Server.Flush()
	assert(Server.Wide.TailBack.Fire(playing.Player, 7, 8, 9, nil))
	leave(playing)
	expect(Memory.Step(), 0, "packets that arrived, of one to a player who left")

	local early = join("early")
	early.Send(refusedHello())
	last.Send(refusedHello())
	leave(early)
end)()
expect(Memory.Step(), 1, "packets that arrived, of one from a player who left and one other")
local another = Memory.AddPlayer(function() end)
expect(another.Player.Name, "Player14", "the name after a player left")
local junk: { any } = table.create(10000)
for _ = 1, 400 do
	if next(held) == nil then
		break
	end
	for index = 1, 10000 do
		junk[index] = { index }
	end
end
expect(next(held), nil, "what is still held of a player who left")
print("pass: a player who left is let go, and a packet from them is not counted")
