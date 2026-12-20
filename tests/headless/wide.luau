--!strict
--!nolint DeprecatedApi
-- Messages of more than three arguments, which each side decodes into a list of its own and
-- hands to listeners from there. `tests/headless.sh` builds the modules this requires and
-- runs it.

local Client = require("./net/client")
local Memory = require("./net/Memory")
local Protocol = require("./net/shared/Protocol")
local Server = require("./net/server")

-- Lune's own instances, which pass the decoders' class checks.
local roblox = (require :: any)("@lune/roblox")

type Kind = "Melee" | "Ranged"
type Gear = { id: number, label: string }
type Loadout = {
	name: string,
	kind: Kind,
	gear: Gear,
	count: number?,
	spares: { Gear },
	counts: { [number]: number },
	note: string,
}
type Packed = { [number]: any, n: number }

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

local function newPart(): BasePart
	return roblox.Instance.new("Part")
end

local function weakValues(): { [any]: any }
	return setmetatable({}, { __mode = "v" }) :: any
end

-- Runs `body`, which returns the instances it sent in a weak table, and then allocates until
-- they have been collected, or until enough garbage has been made to have taken the collector
-- through several cycles. The body runs in a coroutine of its own: the collector marks every
-- register of a running function, and one that has returned can leave values in them.
local function expectReleased(what: string, body: () -> { [any]: any })
	local held = coroutine.wrap(body)()
	local junk: { any } = table.create(10000)
	for _ = 1, 400 do
		if next(held) == nil then
			break
		end
		for index = 1, 10000 do
			junk[index] = { index }
		end
	end
	expect(next(held), nil, `{what}: what was decoded is still held`)
end

-- Moves everything both sides have queued across, and the replies to it.
local function exchange()
	Memory.Step(1)
	Memory.Settle()
end

local function sameGear(actual: Gear, expected: Gear, what: string)
	expect(actual.id, expected.id, `{what} id`)
	expect(actual.label, expected.label, `{what} label`)
end

local function sameLoadout(actual: Packed, expected: Loadout, part: BasePart?, what: string)
	expect(actual.n, 8, `{what}: arguments`)
	expect(actual[1], expected.name, `{what}: name`)
	expect(actual[2], expected.kind, `{what}: kind`)
	sameGear(actual[3], expected.gear, `{what}: gear`)
	expect(actual[4], expected.count, `{what}: count`)
	expect(#actual[5], #expected.spares, `{what}: spares`)
	for index, spare in expected.spares do
		sameGear(actual[5][index], spare, `{what}: spare {index}`)
	end
	local counted = 0
	for key, value in actual[6] do
		counted += 1
		expect(value, expected.counts[key], `{what}: count of {key}`)
	end
	for _ in expected.counts do
		counted -= 1
	end
	expect(counted, 0, `{what}: counts`)
	expect(rawequal(actual[7], part), true, `{what}: part`)
	expect(actual[8], expected.note, `{what}: note`)
end

local function loadout(index: number): Loadout
	local spares: { Gear } = {}
	for spare = 1, index % 3 do
		table.insert(spares, { id = (index * 10 + spare) % 65536, label = `spare{spare}` })
	end
	return {
		name = `loadout{index}`,
		kind = if index % 2 == 0 then "Melee" else "Ranged",
		gear = { id = index % 65536, label = `gear{index % 100}` },
		count = if index % 4 == 0 then nil else index % 256,
		spares = spares,
		counts = if index % 5 == 0 then {} else { [index % 7] = index % 65536, [100] = 1 },
		note = `n{index % 1000}`,
	}
end

local function sixteen(seed: number): { number }
	local values: { number } = table.create(16, 0)
	for field = 1, 16 do
		values[field] = (seed * 31 + field * 7) % 65536
	end
	return values
end

-- What each listener received, by event.
local received: { [string]: { Packed } } = {}
local function take(name: string): { Packed }
	local list = received[name] or {}
	received[name] = nil
	return list
end
local function record(name: string, ...: any)
	local list = received[name]
	if not list then
		list = {}
		received[name] = list
	end
	table.insert(list, table.pack(...))
end

local stops: { [string]: () -> () } = {}
local SERVER_EVENTS: { [string]: any } = {
	Loadout = Server.Wide.Loadout,
	Grid = Server.Wide.Grid,
	Flags = Server.Wide.Flags,
	Spray = Server.Wide.Spray,
	Shot = Server.Wide.Shot,
	Limited = Server.Wide.Limited,
	Tail = Server.Wide.Tail,
	Tick = Server.Wide.Tick,
}
local CLIENT_EVENTS: { [string]: any } = {
	Equipped = Client.Wide.Equipped,
	GridBack = Client.Wide.GridBack,
	FlagsBack = Client.Wide.FlagsBack,
	SprayBack = Client.Wide.SprayBack,
	ShotBack = Client.Wide.ShotBack,
	TailBack = Client.Wide.TailBack,
	TickBack = Client.Wide.TickBack,
}
for name, event in SERVER_EVENTS do
	stops[name] = event.On(function(from: Player, ...: any)
		expect(from, player, `{name}: sender`)
		record(name, ...)
	end)
end
for name, event in CLIENT_EVENTS do
	stops[name] = event.On(function(...: any)
		record(name, ...)
	end)
end

Server.Start()
local started = Memory.Spawn(Client.StartAsync)
Memory.Settle()
expect(started[1], true, "StartAsync")

-- The client's own remote, for packets the generated senders would never write.
local raw: any = nil
Memory.Client.AwaitReliable(Protocol.Scope, function(remote)
	raw = remote
end, function() end)
assert(raw, "the client's remote")

local function fireLoadout(value: Loadout, part: BasePart?)
	assert(
		Client.Wide.Loadout.Fire(
			value.name,
			value.kind,
			value.gear,
			value.count,
			value.spares,
			value.counts,
			part,
			value.note
		)
	)
end

local function fireEquipped(value: Loadout, part: BasePart?)
	assert(
		Server.Wide.Equipped.Fire(
			player,
			value.name,
			value.kind,
			value.gear,
			value.count,
			value.spares,
			value.counts,
			part,
			value.note
		)
	)
end

-- Sends `frames` Loadouts each way, each with a part, and checks what arrived.
local function loadouts(frames: number, seed: number): { [any]: any }
	local held = weakValues()
	for index = 1, frames do
		local part = if (seed + index) % 3 == 0 then nil else newPart()
		held[index] = part
		fireLoadout(loadout(seed + index), part)
		fireEquipped(loadout(seed + index), part)
	end
	exchange()
	for _, name in { "Loadout", "Equipped" } do
		local got = take(name)
		expect(#got, frames, `{name}, {frames} frames: messages`)
		for index, values in got do
			local what = `{name}, {frames} frames: {index}`
			sameLoadout(values, loadout(seed + index), held[index], what)
		end
	end
	return held
end

-- Values of every kind, an instance among them, arrive whole on both sides.
expectReleased("loadouts", function()
	return loadouts(12, 0)
end)
print("pass: mixed values, instances among them, arrive whole on both sides")

-- Nil keeps its place, in the middle and at the end.
do
	local patterns: { { number? } } = {
		{ nil, 2, nil, 4, nil, nil },
		{ 1, nil, nil, nil, nil, 6 },
		{ nil, nil, nil, nil, nil, nil },
		{ 1, 2, 3, 4, 5, 6 },
	}
	for _, pattern in patterns do
		local a, b, c, d, e, f = table.unpack(pattern, 1, 6)
		assert(Client.Wide.Flags.Fire(a, b, c, d, e, f))
		assert(Server.Wide.FlagsBack.Fire(player, a, b, c, d, e, f))
	end
	exchange()
	for _, name in { "Flags", "FlagsBack" } do
		local got = take(name)
		expect(#got, #patterns, `{name}: messages`)
		for index, pattern in patterns do
			expect(got[index].n, 6, `{name} {index}: arguments`)
			for field = 1, 6 do
				expect(got[index][field], pattern[field], `{name} {index}: argument {field}`)
			end
		end
	end
end
print("pass: nil keeps its place")

-- Wide and narrow messages in one packet keep their order and their own values, and
-- unreliable ones arrive batched and unbatched.
do
	for round = 1, 20 do
		local v = sixteen(round)
		assert(Client.Wide.Grid.Fire(table.unpack(v, 1, 16)))
		assert(Server.Wide.GridBack.Fire(player, table.unpack(v, 1, 16)))
		assert(Client.Wide.Tick.Fire(round))
		assert(Server.Wide.TickBack.Fire(player, round))
		assert(Client.Wide.Flags.Fire(round, nil, round))
		assert(Server.Wide.FlagsBack.Fire(player, round, nil, round))
		fireLoadout(loadout(round))
		fireEquipped(loadout(round))
		assert(Client.Wide.Spray.Fire(round, 1, 2, 3))
		assert(Server.Wide.SprayBack.Fire(player, round, 1, 2, 3))
		assert(Client.Wide.Shot.Fire(round, 4, 5, 6))
		assert(Server.Wide.ShotBack.Fire(player, round, 4, 5, 6))
	end
	exchange()
	local sides = {
		{ "Grid", "Tick", "Flags", "Loadout" },
		{ "GridBack", "TickBack", "FlagsBack", "Equipped" },
	}
	for _, side in sides do
		local grids, ticks, flags, sent = take(side[1]), take(side[2]), take(side[3]), take(side[4])
		expect(#grids, 20, `{side[1]}: messages`)
		expect(#ticks, 20, `{side[2]}: messages`)
		expect(#flags, 20, `{side[3]}: messages`)
		expect(#sent, 20, `{side[4]}: messages`)
		for round = 1, 20 do
			local v = sixteen(round)
			for field = 1, 16 do
				expect(grids[round][field], v[field], `{side[1]} {round}: argument {field}`)
			end
			expect(ticks[round][1], round, `{side[2]} {round}`)
			expect(flags[round].n, 6, `{side[3]} {round}: arguments`)
			expect(flags[round][1], round, `{side[3]} {round}: first`)
			expect(flags[round][2], nil, `{side[3]} {round}: second`)
			expect(flags[round][3], round, `{side[3]} {round}: third`)
			expect(flags[round][4], nil, `{side[3]} {round}: fourth`)
			sameLoadout(sent[round], loadout(round), nil, `{side[4]} {round}`)
		end
	end
	for _, name in { "Spray", "SprayBack", "Shot", "ShotBack" } do
		local got = take(name)
		expect(#got, 20, `{name}: messages`)
		-- Unreliable packets of one frame can arrive in any order.
		table.sort(got, function(left: Packed, right: Packed)
			return left[1] < right[1]
		end)
		local first = if string.sub(name, 1, 4) == "Shot" then 4 else 1
		for round, values in got do
			expect(values.n, 4, `{name} {round}: arguments`)
			expect(values[1], round, `{name} {round}: first`)
			for field = 2, 4 do
				expect(values[field], first + field - 2, `{name} {round}: argument {field}`)
			end
		end
	end
end
print("pass: wide and narrow messages keep their order and their values")

-- Packets on either side of the list's limits: up to 64 values are cleared one by one and
-- more all at once, and past 1,024 the list is replaced. The packet after each sees only its
-- own values, and nothing of any of them stays held.
for _, frames in { 1, 8, 9, 128, 129, 1, 8 } do
	expectReleased(`{frames} loadouts`, function()
		return loadouts(frames, frames * 1000)
	end)
end
-- Values at the end of a packet are released too, either side of 64 values.
for _, frames in { 1, 16, 17, 1 } do
	expectReleased(`{frames} tails`, function()
		local held = weakValues()
		for index = 1, frames do
			local part = newPart()
			held[index] = part
			assert(Client.Wide.Tail.Fire(index, 2, 3, part))
			assert(Server.Wide.TailBack.Fire(player, index, 2, 3, part))
		end
		exchange()
		for _, name in { "Tail", "TailBack" } do
			local got = take(name)
			expect(#got, frames, `{name}, {frames} frames: messages`)
			for index, values in got do
				expect(values.n, 4, `{name} {index}: arguments`)
				expect(values[1], index, `{name} {index}: first`)
				expect(rawequal(values[4], held[index]), true, `{name} {index}: part`)
			end
		end
		return held
	end)
end
for _, frames in { 65, 64, 4, 5 } do
	for index = 1, frames do
		local v = sixteen(index)
		assert(Client.Wide.Grid.Fire(table.unpack(v, 1, 16)))
		assert(Server.Wide.GridBack.Fire(player, table.unpack(v, 1, 16)))
	end
	exchange()
	assert(Client.Wide.Flags.Fire())
	assert(Server.Wide.FlagsBack.Fire(player))
	exchange()
	for _, name in { "Grid", "GridBack" } do
		local got = take(name)
		expect(#got, frames, `{name}, {frames} frames: messages`)
		for index, values in got do
			expect(values[16], sixteen(index)[16], `{name}, {frames} frames: {index}`)
		end
	end
	for _, name in { "Flags", "FlagsBack" } do
		local got = take(name)
		expect(#got, 1, `{name} after {frames} wide frames: messages`)
		expect(got[1].n, 6, `{name} after {frames} wide frames: arguments`)
		for field = 1, 6 do
			expect(got[1][field], nil, `{name} after {frames} wide frames: argument {field}`)
		end
	end
end
print("pass: packets around the list's limits, and the packets after them")

-- A listener that yields keeps what it was given while later frames and packets are
-- decoded into the list it came from.
do
	local waiting: { thread } = {}
	local afterwards: { Packed } = {}
	local stop = Server.Wide.Loadout.On(function(_from, name, ...)
		if string.sub(name, 1, 5) == "first" then
			table.insert(waiting, coroutine.running())
			coroutine.yield()
			table.insert(afterwards, table.pack(name, ...))
		end
	end)
	local function first(round: number): Loadout
		local value = loadout(round)
		value.name = `first{round}`
		return value
	end
	for round = 1, 3 do
		fireLoadout(first(round))
		fireLoadout(loadout(100 + round))
		exchange()
	end
	for round = 1, 3 do
		for index = 1, 20 do
			fireLoadout(loadout(round * 1000 + index))
		end
		exchange()
	end
	take("Loadout")
	expect(#waiting, 3, "listeners waiting")
	for _, thread in waiting do
		coroutine.resume(thread)
	end
	expect(#afterwards, 3, "listeners that went on")
	for round, values in afterwards do
		sameLoadout(values, first(round), nil, `yielded {round}`)
	end
	stop()
end
print("pass: a listener that yields keeps its arguments")

-- Listeners that send, flush, connect, disconnect, fail and yield in the middle of a packet
-- leave the frames after them as they were.
do
	local calls: { string } = {}
	local late: (() -> ())? = nil
	local stopSecond: (() -> ())? = nil
	local yielded: thread? = nil
	local stopFirst = Server.Wide.Grid.On(function(_from, a, ...)
		table.insert(calls, `first {a}`)
		if a == 1 then
			late = Server.Wide.Grid.On(function(_who, seen)
				table.insert(calls, `late {seen}`)
			end)
			assert(stopSecond, "the second listener")()
			assert(Server.Wide.GridBack.Fire(player, a, ...))
			Server.Flush()
			yielded = coroutine.running()
			coroutine.yield()
		end
	end)
	stopSecond = Server.Wide.Grid.On(function(_from, a)
		table.insert(calls, `second {a}`)
	end)
	local stopFailing = Server.Wide.Grid.On(function(_from, a)
		if a == 2 then
			error("a listener that fails on purpose")
		end
	end)
	local function grid(seed: number): { number }
		local v = sixteen(seed)
		v[1] = seed
		return v
	end
	-- The recorder was connected first, so it sees every frame before these do.
	for seed = 1, 3 do
		assert(Client.Wide.Grid.Fire(table.unpack(grid(seed), 1, 16)))
	end
	exchange()
	expect(
		table.concat(calls, ", "),
		"first 1, first 2, late 2, first 3, late 3",
		"listeners called"
	)
	local got = take("Grid")
	expect(#got, 3, "Grid messages beside them")
	for seed, values in got do
		local v = grid(seed)
		for field = 1, 16 do
			expect(values[field], v[field], `Grid {seed}: argument {field}`)
		end
	end
	local back = take("GridBack")
	expect(#back, 1, "what a listener sent")
	expect(back[1][16], sixteen(1)[16], "its last argument")
	stopFirst()
	stopFailing()
	assert(late, "the late listener")()
	local thread = assert(yielded, "the listener that yielded")
	coroutine.close(thread)
end
print("pass: listeners that send, connect, disconnect, fail and yield leave the rest alone")

-- Frames that are refused, over their rate, unheard, or whose listener fails leave nothing
-- behind.
local function frame(name: string, payload: buffer): buffer
	local length = buffer.len(payload)
	local framed = buffer.create(4 + length)
	buffer.writeu16(framed, 0, ids[name])
	buffer.writeu16(framed, 2, length)
	buffer.copy(framed, 4, payload)
	return framed
end

local function joined(frames: { buffer }): buffer
	local size = 0
	for _, framed in frames do
		size += buffer.len(framed)
	end
	local packet = buffer.create(size)
	local at = 0
	for _, framed in frames do
		buffer.copy(packet, at, framed)
		at += buffer.len(framed)
	end
	return packet
end

-- A Loadout with a part and no spares or counts, with its note as given.
local function rawLoadout(note: string): buffer
	local name = "raw"
	local label = "gear"
	local payload = buffer.create(1 + #name + 1 + 3 + #label + 4 + 1 + #note)
	local at = 0
	local function u8(value: number)
		buffer.writeu8(payload, at, value)
		at += 1
	end
	local function text(value: string)
		u8(#value)
		buffer.writestring(payload, at, value)
		at += #value
	end
	text(name)
	u8(1)
	buffer.writeu16(payload, at, 7)
	at += 2
	text(label)
	-- No count, no spares, no counts, and a part.
	u8(0)
	u8(0)
	u8(0)
	u8(1)
	text(note)
	return frame("Wide.Loadout", payload)
end

-- Flags whose second tag is as given, with the others present and holding their position.
local function rawFlags(secondTag: number): buffer
	local payload = buffer.create(6 * 3 - if secondTag == 0 then 2 else 0)
	local at = 0
	for field = 0, 5 do
		local tag = if field == 1 then secondTag else 1
		buffer.writeu8(payload, at, tag)
		at += 1
		if tag ~= 0 then
			buffer.writeu16(payload, at, field)
			at += 2
		end
	end
	return frame("Wide.Flags", payload)
end

-- Sends a packet the client's encoder did not write, with one new part for each Loadout.
local function sendRaw(held: { [any]: any }, frames: { buffer }, parts: number)
	local references = table.create(parts)
	for index = 1, parts do
		local part = newPart()
		table.insert(held, part)
		references[index] = part
	end
	raw:FireServer(joined(frames), references)
	exchange()
end

expectReleased("frames refused, failed, over their rate and unheard", function()
	local held = weakValues()
	-- The decoder of a later frame refuses it.
	sendRaw(held, { rawLoadout("ok"), rawFlags(5) }, 1)
	-- A Loadout decoder refuses its own frame after taking its part.
	sendRaw(held, { rawLoadout("ok"), rawLoadout("\255") }, 2)
	expect(#take("Loadout"), 0, "Loadout messages from refused packets")
	expect(#take("Flags"), 0, "Flags messages from refused packets")
	-- The packet after them has only its own values.
	sendRaw(held, { rawLoadout("ok"), rawFlags(0) }, 1)
	local after = take("Loadout")
	expect(#after, 1, "the Loadout after them")
	expect(after[1][8], "ok", "its note")
	local flags = take("Flags")
	expect(#flags, 1, "the Flags after them")
	expect(flags[1][2], nil, "its second argument")
	expect(flags[1][3], 2, "its third")
	-- A listener that fails.
	local stopFailing = Server.Wide.Loadout.On(function()
		error("a listener that fails on purpose")
	end)
	sendRaw(held, { rawLoadout("a"), rawLoadout("b") }, 2)
	stopFailing()
	expect(#take("Loadout"), 2, "Loadout messages beside a failing listener")
	-- Frames over their rate, which are decoded and not delivered.
	for _ = 1, 6 do
		local part = newPart()
		table.insert(held, part)
		assert(Client.Wide.Limited.Fire(part, 1, 2, 3))
	end
	exchange()
	expect(#take("Limited"), 2, "Limited messages within its rate")
	-- Frames with no listener.
	stops.Loadout()
	sendRaw(held, { rawLoadout("c"), rawLoadout("d") }, 2)
	expect(#take("Loadout"), 0, "Loadout messages with no listener")
	return held
end)
print("pass: refused, failed, limited and unheard frames leave nothing behind")

-- A request of four values gets its reply by its call number, and its refusal too.
do
	local unhandled = Memory.Spawn(Client.Wide.Total.CallAsync, 1, 2, 3, 4)
	exchange()
	expect(unhandled[1].Error, "NoHandler", "a call nothing handles")
	Server.Wide.Total.Handle(function(_from, a, b, c, d)
		return a + b * 10 + c * 100 + d * 1000
	end)
	local calls = {}
	for index = 1, 20 do
		calls[index] = Memory.Spawn(Client.Wide.Total.CallAsync, index % 10, 2, 3, 4)
	end
	exchange()
	for index, call in calls do
		expect(call[1].Ok, true, `call {index}`)
		expect(call[1].Value, index % 10 + 4320, `call {index}'s value`)
	end
end
print("pass: requests of four values")

-- Receiving a packet of wide messages allocates what a packet of one-argument messages
-- does. The listeners here do nothing, so that only the transports allocate. `gcinfo` counts
-- whole kilobytes, which would hide a table or two, so this reads the heap in bytes.
do
	for _, name in { "Grid", "Tick", "GridBack", "TickBack" } do
		stops[name]()
	end
	local quiet: { () -> () } = {
		Server.Wide.Grid.On(function() end),
		Server.Wide.Tick.On(function() end),
		Client.Wide.GridBack.On(function() end),
		Client.Wide.TickBack.On(function() end),
	}
	local function mostCommon(send: () -> ()): number
		local counts: { [number]: number } = {}
		local best, bestCount = 0, 0
		for _ = 1, 60 do
			send()
			local before = collectgarbage("count")
			Memory.Step(1)
			local bytes = math.round((collectgarbage("count") - before) * 1024)
			counts[bytes] = (counts[bytes] or 0) + 1
			if counts[bytes] > bestCount then
				best, bestCount = bytes, counts[bytes]
			end
		end
		return best
	end
	local v = sixteen(9)
	local narrowToServer = mostCommon(function()
		for _ = 1, 32 do
			assert(Client.Wide.Tick.Fire(9))
		end
		Client.Flush()
	end)
	local wideToServer = mostCommon(function()
		for _ = 1, 32 do
			assert(Client.Wide.Grid.Fire(table.unpack(v, 1, 16)))
		end
		Client.Flush()
	end)
	expect(wideToServer, narrowToServer, "bytes a packet of 32 wide messages takes on the server")
	local narrowToClient = mostCommon(function()
		for _ = 1, 32 do
			assert(Server.Wide.TickBack.Fire(player, 9))
		end
		Server.Flush()
	end)
	local wideToClient = mostCommon(function()
		for _ = 1, 32 do
			assert(Server.Wide.GridBack.Fire(player, table.unpack(v, 1, 16)))
		end
		Server.Flush()
	end)
	expect(wideToClient, narrowToClient, "bytes a packet of 32 wide messages takes on the client")
	for _, stop in quiet do
		stop()
	end
end
print("pass: a packet of wide messages allocates no more than one of narrow ones")
