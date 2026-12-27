--!strict
-- The client against a server this script plays: every kind of packet it has to refuse, which
-- a server of Frit's never sends. Each is counted once, and nothing in it reaches a listener.
-- `tests/headless.sh` runs it.

local Client = require("./net/client")
local Memory = require("./net/Memory")
local Protocol = require("./net/shared/Protocol")

-- docs/spec/wire.md: a frame's header and the control messages.
local FRAME_HEADER = 4
local HELLO = 0
local WELCOME = 1
local READY = 3
local NO_MESSAGE = 65535

local limits = Protocol.Limits
local player = Memory.Player

local function expect(actual: any, expected: any, what: string)
	if actual ~= expected then
		error(`{what}: expected {expected}, got {actual}`, 2)
	end
end

local ids: { [string]: number } = {}
for id, message in Protocol.Messages do
	ids[message.Name] = id
end

-- A frame, whose header can say another length than its payload has.
local function frame(id: number, payload: string, length: number?): string
	return string.pack("<I2I2", id, length or #payload) .. payload
end

local scope, reliable, second = Memory.Server.Open(Protocol.Scope, true)
local unreliable = second :: Memory.ServerRemote
local fromClient: { buffer } = {}
reliable.OnServerEvent:Connect(function(_who: Player, packet: buffer)
	table.insert(fromClient, packet)
end)
Memory.Server.Publish(scope)

local heard = 0
Client.Tally.Down.On(function()
	heard += 1
end)
Client.Tally.Rain.On(function()
	heard += 1
end)
Client.Shop.Stocked.On(function()
	heard += 1
end)

local refused = 0
local function refuse(remote: Memory.ServerRemote, packet: string, what: string, references: any?)
	remote:FireClient(player, buffer.fromstring(packet), references)
	Memory.Settle()
	refused += 1
	expect(Client.Counters().DroppedPackets.MalformedPacket, refused, what)
	expect(heard, 0, `{what}: messages that reached a listener`)
	expect(Client.Counters().ReceivedPackets, 0, `{what}: packets received`)
end

local down = frame(ids["Tally.Down"], "\1\0")
local rain = frame(ids["Tally.Rain"], "\1\0")

local started = Memory.Spawn(Client.StartAsync)
Memory.Settle()
expect(buffer.readu16(fromClient[1], 0), HELLO, "what the client sends first")
refuse(reliable, down, "a message before the welcome")
refuse(reliable, frame(WELCOME, "\1"), "a welcome with a payload")
expect(started.n, 0, "StartAsync yields until the welcome")
reliable:FireClient(player, buffer.fromstring(frame(WELCOME, "")), nil)
Memory.Settle()
expect(started[1], true, "StartAsync")
expect(buffer.readu16(fromClient[2], 0), READY, "what the client sends next")

refuse(reliable, frame(WELCOME, ""), "a second welcome")
refuse(reliable, "", "a packet of no bytes")
refuse(reliable, string.sub(down, 1, FRAME_HEADER - 1), "less than a frame's header")
refuse(reliable, down .. "\1\0", "less than one after a frame")
refuse(reliable, down, "something else in place of the references", "text")
refuse(unreliable, rain, "references beside an unreliable packet", {})
refuse(unreliable, string.rep(rain, limits.UnreliablePacket // #rain + 1), "too many bytes")
refuse(reliable, frame(NO_MESSAGE, "\1\0"), "a message that does not exist")
refuse(reliable, frame(ids["Tally.Up"], "\1\0"), "a message to the server")
refuse(reliable, rain, "an unreliable message in a reliable packet")
refuse(unreliable, down, "a reliable message in an unreliable packet")
refuse(reliable, frame(ids["Tally.Down"], "\1"), "a payload that is too short")
refuse(reliable, frame(ids["Tally.Down"], "\1\0", 4), "a length past the packet's end")
refuse(reliable, frame(ids["Tally.Down"], "\1\0\1"), "a run with half a payload")
refuse(reliable, frame(ids["Shop.Stocked"], string.rep("\0", 60)), "a payload that is too long")
refuse(reliable, frame(ids["Shop.Stocked"], "\9" .. string.rep("\0", 48)), "too many entries")
refuse(reliable, down .. frame(ids["Shop.Stocked"], "\1"), "a bad frame after a good one")
refuse(
	reliable,
	frame(ids["Tally.Down"], string.rep("\1\0", limits.FramesToClient + 1)),
	"a run of too many messages"
)
refuse(reliable, string.rep(down, limits.FramesToClient + 1), "too many frames")

-- What it takes is counted whole, a run as each of its messages.
local run = frame(ids["Tally.Down"], string.rep("\1\0", 5))
reliable:FireClient(player, buffer.fromstring(down .. run), {})
unreliable:FireClient(player, buffer.fromstring(rain .. rain), nil)
Memory.Settle()
local counters = Client.Counters()
expect(heard, 8, "messages heard")
expect(counters.ReceivedPackets, 2, "packets received")
expect(counters.ReceivedBytes, #down + #run + 2 * #rain, "bytes received")
expect(counters.ReceivedMessages, 8, "messages received")

-- A listener that closes the client ends what is left of the packet, and nothing in it is lost
-- for another reason: not the reply to a call that closing has ended, nor the message after it.
local call = Memory.Spawn(Client.Tally.Ask.CallAsync, 5)
Memory.Settle()
local asked = fromClient[3]
expect(buffer.readu16(asked, 0), ids["Tally.Ask"], "what the client sends for a call")
local callNumber = buffer.readu32(asked, FRAME_HEADER)
Client.Tally.Down.On(function()
	Client.Destroy()
end)
local reply = frame(ids["Tally.Ask"], string.pack("<I4BI2", callNumber, 0, 5))
reliable:FireClient(player, buffer.fromstring(down .. reply .. down), nil)
Memory.Settle()
expect(call[1].Error, "Closed", "the call's error")
expect(heard, 9, "messages heard before the client closed")
counters = Client.Counters()
expect(counters.ReceivedMessages, 11, "messages received with it")
expect(next(counters.DroppedMessages.LateReply), nil, "a reply counted as late")
expect(next(counters.DroppedMessages.NoListener), nil, "a message counted as unheard")

-- A closed client looks at nothing.
reliable:FireClient(player, buffer.fromstring(""), nil)
Memory.Settle()
expect(Client.Counters().DroppedPackets.MalformedPacket, refused, "packets refused once closed")

print(`headless: the client refused {refused} packets and counted each`)
