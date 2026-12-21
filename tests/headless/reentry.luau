--!strict
-- A listener that runs a frame of the test link while the packet it came from still has
-- frames to deliver, and another packet is waiting behind it. `tests/headless.sh` builds the
-- modules this requires and runs it.

local Client = require("./net/client")
local Memory = require("./net/Memory")
local Server = require("./net/server")

local function expect(actual: any, expected: any, what: string)
	if actual ~= expected then
		error(`{what}: expected {expected}, got {actual}`, 2)
	end
end

local arrived: { string } = {}
local refusals: { string } = {}

local function refused(run: (...any) -> ...any)
	local ran, problem = pcall(run)
	expect(ran, false, "a frame run from a listener")
	table.insert(refusals, tostring(problem))
end

Server.Shop.Aimed.On(function(_player, at)
	table.insert(arrived, `Aimed {at}`)
	if at == 1 then
		refused(Memory.Step)
		refused(Memory.Settle)
	end
end)
Server.Shop.Moved.On(function(_player, x)
	table.insert(arrived, `Moved {x}`)
end)

Server.Start()
local started = Memory.Spawn(Client.StartAsync)
Memory.Settle()
expect(started[1], true, "StartAsync")

-- One packet of three frames, then an unreliable packet queued behind it.
for at = 1, 3 do
	assert(Client.Shop.Aimed.Fire(at))
end
Client.Flush()
assert(Client.Shop.Moved.Fire(7, 0))
-- The frame that was run from goes on, and throws what was refused once it is over.
local stepped, problem = pcall(Memory.Step :: any, 0)
expect(stepped, false, "the frame a listener ran another from")
expect(#refusals, 2, "frames refused")
for _, refusal in { problem, table.unpack(refusals) } do
	local found = string.find(tostring(refusal), "cannot run inside a frame", 1, true)
	assert(found, `refused with: {refusal}`)
end
expect(table.concat(arrived, ", "), "Aimed 1, Aimed 2, Aimed 3, Moved 7", "what arrived")

assert(Client.Shop.Aimed.Fire(4))
Memory.Settle()
expect(arrived[#arrived], "Aimed 4", "what arrived a frame later")
print("pass: a frame run from a listener is refused, and the packets around it arrive")
