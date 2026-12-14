--!strict
-- The generated codecs on their own: the bytes they write, and what they refuse to read or
-- write. Nothing here touches a remote.

local ReplicatedStorage = game:GetService("ReplicatedStorage")

local Tests = ReplicatedStorage.Tests
local edge = ReplicatedStorage["Edge Shared"].network
local main = ReplicatedStorage.Shared.network

local Check = require(Tests.Check)
local Combat = require(main.Messages.Combat)
local EdgeCodecs = require(edge.Codecs.Edge)
local EdgeMessages = require(edge.Messages.Edge)
local EdgeProtocol = require(edge.Protocol)
local EdgeTypes = require(edge.Types.Edge)
local Harness = require(script.Parent.Parent.Harness)
local Inventory = require(main.Messages.Inventory)
local InventoryTypes = require(main.Types.Inventory)
local Samples = require(Tests.Samples)
local Wire = require(edge.Runtime.Wire)

type Mutation = { any }

local FRAME_HEADER = 4
local DAMAGED_BYTES = { 0x00, 0x02, 0x7f, 0x80, 0xff }
local SCRATCH = buffer.create(65539)
-- A channel above 1, kept out of the call so that the linter does not object to it.
local OVER_BRIGHT = 2

local function repeated(value: any, count: number): { any }
	local list = table.create(count)
	for _ = 1, count do
		table.insert(list, value)
	end
	return list
end

-- A field, a value the encoder must refuse for it, and the text the error must contain.
local BAD_FIELDS: { Mutation } = {
	{ "flag", 1, "Edge.Everything.flag" },
	{ "small", 128, "Edge.Everything.small" },
	{ "small", 1.5, "Edge.Everything.small" },
	{ "medium", "3", "Edge.Everything.medium" },
	{ "wide", -1, "Edge.Everything.wide" },
	{ "wide", 4294967296, "Edge.Everything.wide" },
	{ "precise", 0 / 0, "Edge.Everything.precise" },
	{ "precise", math.huge, "Edge.Everything.precise" },
	{ "bounded", 1.6, "Edge.Everything.bounded" },
	{ "ratio", -math.huge, "Edge.Everything.ratio" },
	-- Finite as a double, infinite once rounded to single precision.
	{ "ratio", 3.5e38, "Edge.Everything.ratio" },
	{ "name", "", "Edge.Everything.name" },
	{ "name", string.rep("a", 301), "Edge.Everything.name" },
	{ "name", "\255", "Edge.Everything.name" },
	{ "name", 5, "Edge.Everything.name" },
	{ "blob", buffer.create(1025), "Edge.Everything.blob" },
	{ "blob", "text", "Edge.Everything.blob" },
	{ "at", Vector3.new(0 / 0, 0, 0), "Edge.Everything.at" },
	{ "at", CFrame.identity, "Edge.Everything.at" },
	{ "plane", Vector3.zero, "Edge.Everything.plane" },
	{ "tint", Color3.new(OVER_BRIGHT, 0, 0), "Edge.Everything.tint" },
	{ "frame", CFrame.new(0 / 0, 0, 0), "Edge.Everything.frame" },
	{ "frame", Vector3.zero, "Edge.Everything.frame" },
	{ "paint", Color3.new(1, 0, 0), "Edge.Everything.paint" },
	{ "paint", 21, "Edge.Everything.paint" },
	{ "moment", 0, "Edge.Everything.moment" },
	{ "moment", os.time(), "Edge.Everything.moment" },
	{ "counts", { [65536] = 1 }, "Edge.Counts key" },
	{ "counts", { [1] = -1 }, "Edge.Counts[]" },
	{ "counts", table.create(9, 0), "a map of at most 8 entries" },
	{ "tags", {}, "a set of 1 to 4 elements" },
	{ "tags", { a = 1 }, "Edge.Tags[]" },
	{ "tags", { [5] = true }, "Edge.Tags key" },
	{ "byMode", { Sideways = Samples.Minimal().inner }, "Edge.Mode" },
	{ "byMode", "Off", "Edge.ByMode" },
	{ "tagSets", { {} }, "a set of 1 to 4 elements" },
	{ "mode", "Maybe", "Edge.Mode" },
	{ "mode", 1, "Edge.Mode" },
	{ "inner", 5, "Edge.Inner" },
	{ "inner", { a = 7, b = 6, typeof = true, buffer = buffer.create(4) }, "Edge.Inner.b" },
	{ "inner", { a = 7, b = 0, typeof = true, buffer = buffer.create(3) }, "Edge.Inner.buffer" },
	{ "shape", { kind = "Triangle" }, "Edge.Shape.kind" },
	{ "shape", { kind = "Circle", radius = -1 }, "Edge.Shape.Circle.radius" },
	{ "shape", {}, "Edge.Shape.kind" },
	{ "shape", "Empty", "Edge.Shape" },
	{ "maybe", 5, "Edge.Inner" },
	{ "list", table.create(301, 1), "Edge.Everything.list" },
	{ "list", { 1, nil, 3 } :: { any }, "Edge.Everything.list" },
	{ "list", { 1.5 }, "Edge.Everything.list[]" },
	{ "list", setmetatable({}, {}), "Edge.Everything.list" },
	{ "list", { [1] = 1, [3] = 3 }, "Edge.Everything.list" },
	{ "grid", { { 1, 2, 3 } }, "Edge.Everything.grid" },
	{ "grid", { { 1, 2 }, { 3, 4 } }, "Edge.Everything.grid[]" },
	{ "names", { "ninebytes" }, "Edge.Everything.names[]" },
	{ "names", { "a", "b", "c", "d", "e" }, "Edge.Everything.names" },
	{ "shapes", repeated({ kind = "Empty" }, 5), "Edge.Everything.shapes" },
	{ "modes", { "Off" }, "Edge.Everything.modes" },
	{ "modes", { "Off", "Bad" }, "Edge.Mode" },
	{ "offset", 256, "Edge.Everything.offset" },
}

local function messageId(name: string): number
	for id, message in EdgeProtocol.Messages do
		if message.Name == name then
			return id
		end
	end
	error(`no message named {name}`)
end

-- Untyped, for calls that are expected to fail with something other than a value.
local decodeSend = EdgeMessages.DecodeSend :: any

local function encodeSend(value: EdgeTypes.Everything): number
	return EdgeMessages.EncodeSend(SCRATCH, FRAME_HEADER, value)
end

local function bytes(frameEnd: number): string
	return Check.Hex(SCRATCH, FRAME_HEADER, frameEnd)
end

local function vectors()
	Check.Equal(
		bytes(EdgeMessages.EncodeCounted(SCRATCH, FRAME_HEADER, 0x01020304)),
		"04 03 02 01",
		"a u32"
	)
	Check.Equal(
		bytes(
			EdgeMessages.EncodeNames(
				SCRATCH,
				FRAME_HEADER,
				1,
				2,
				3,
				4,
				5,
				6,
				7,
				8,
				9,
				10,
				11,
				12,
				13,
				14
			)
		),
		"01 02 03 04 05 06 07 08 09 0a 0b 0c 0d 0e",
		"arguments in order"
	)
	Check.Equal(
		bytes(EdgeMessages.EncodeSparse(SCRATCH, FRAME_HEADER, 7, nil, "hi")),
		"07 00 01 02 68 69",
		"an absent optional and a present string"
	)
	local inner: EdgeTypes.Inner =
		{ a = 7, b = -5, typeof = true, buffer = buffer.fromstring("abcd") }
	Check.Equal(
		bytes(EdgeMessages.EncodeSparse(SCRATCH, FRAME_HEADER, 7, inner, nil)),
		"07 01 07 fb ff ff ff 01 04 61 62 63 64 00",
		"a present struct"
	)
	Check.Equal(
		bytes(EdgeMessages.EncodeBig(SCRATCH, FRAME_HEADER, buffer.fromstring("xyz"))),
		"03 00 78 79 7a",
		"a two-byte length prefix"
	)

	Check.Equal(Check.Hex(SCRATCH, 0, EdgeCodecs.WriteMode(SCRATCH, 0, "Auto")), "02", "an enum")
	local box: EdgeTypes.Shape = { kind = "Box", size = Vector2.new(3, 4), limit = 65535 }
	Check.Equal(
		Check.Hex(SCRATCH, 0, EdgeCodecs.WriteShape(SCRATCH, 0, box)),
		"01 00 00 40 40 00 00 80 40 ff ff",
		"a union variant with fields"
	)
	local circle: EdgeTypes.Shape = { kind = "Circle", radius = 2.5 }
	Check.Equal(
		Check.Hex(SCRATCH, 0, EdgeCodecs.WriteShape(SCRATCH, 0, circle)),
		"00 00 00 20 40",
		"the first union variant"
	)
	local empty: EdgeTypes.Shape = { kind = "Empty" }
	Check.Equal(
		Check.Hex(SCRATCH, 0, EdgeCodecs.WriteShape(SCRATCH, 0, empty)),
		"02",
		"a union variant without fields"
	)

	local items: { InventoryTypes.Item } = {
		{
			stack = { item = 42, amount = 999 },
			rarity = "Epic",
			label = "abc",
			tint = Color3.new(1, 0, 0.5),
		},
	}
	Check.Equal(
		Check.Hex(SCRATCH, 0, Inventory.EncodeUpdated(SCRATCH, 0, items)),
		"01 2a 00 00 00 e7 03 02 01 03 61 62 63 ff 00 80",
		"an array of structs"
	)
	Check.Equal(
		Check.Hex(SCRATCH, 0, Inventory.EncodeDropped(SCRATCH, 0, 3, Vector3.new(1.5, -2.25, 0))),
		"03 00 00 c0 3f 00 00 10 c0 00 00 00 00",
		"a Vector3"
	)
	Check.Equal(
		Check.Hex(SCRATCH, 0, Combat.EncodeHit(SCRATCH, 0, 513, Vector3.zero)),
		"01 02 00 00 00 00 00 00 00 00 00 00 00 00",
		"an alias of u16"
	)
end

local function roundTrips()
	for _, name in { "Full", "Minimal" } do
		local frameEnd = encodeSend(Samples.ByName(name))
		Wire.ResetCost(math.huge)
		local stopped, value = EdgeMessages.DecodeSend(SCRATCH, FRAME_HEADER, frameEnd)
		Check.Equal(stopped, frameEnd, `{name}: where decoding stopped`)
		Check.Same(value, Samples.ByName(name), name)
	end
end

local function truncation()
	local minSize = EdgeProtocol.Messages[messageId("Edge.Send")].MinSize
	for _, name in { "Full", "Minimal" } do
		local frameEnd = encodeSend(Samples.ByName(name))
		for cut = FRAME_HEADER + minSize, frameEnd - 1 do
			Wire.ResetCost(math.huge)
			local ok, problem = pcall(decodeSend, SCRATCH, FRAME_HEADER, cut)
			if ok or problem ~= Wire.Malformed then
				error(`{name} cut at {cut} of {frameEnd}: {if ok then "decoded" else problem}`, 0)
			end
		end
	end
end

local function damage()
	local costLimit = EdgeProtocol.Limits.DecodeCostToServer
	for _, name in { "Full", "Minimal" } do
		local frameEnd = encodeSend(Samples.ByName(name))
		local copy = buffer.create(frameEnd)
		for position = FRAME_HEADER, frameEnd - 1 do
			for _, byte in DAMAGED_BYTES do
				buffer.copy(copy, 0, SCRATCH, 0, frameEnd)
				buffer.writeu8(copy, position, byte)
				Wire.ResetCost(costLimit)
				local ok, problem = pcall(decodeSend, copy, FRAME_HEADER, frameEnd)
				if not ok and problem ~= Wire.Malformed and problem ~= Wire.OverCost then
					error(`{name} with byte {position} set to {byte}: {problem}`, 0)
				end
			end
		end
	end
end

local function decodeCost()
	local frameEnd = encodeSend(Samples.Full())
	Wire.ResetCost(100)
	local ok, problem = pcall(decodeSend, SCRATCH, FRAME_HEADER, frameEnd)
	Check.Equal(ok, false, "decoding 300 elements on a budget of 100")
	Check.Equal(problem, Wire.OverCost, "the failure")
	-- An encoder may charge without clearing the count, and must not meet the decoder's limit.
	Check.Equal(Wire.TakeCost() > 100, true, "what was charged")
	Wire.Charge(1)

	Wire.ResetCost(math.huge)
	EdgeMessages.DecodeSend(SCRATCH, FRAME_HEADER, frameEnd)
	local full = Wire.Cost()
	frameEnd = encodeSend(Samples.Minimal())
	Wire.ResetCost(math.huge)
	EdgeMessages.DecodeSend(SCRATCH, FRAME_HEADER, frameEnd)
	Check.Equal(Wire.Cost(), 0, "the cost of a value at its minimum, beyond the message's own")
	if full < 300 then
		error(`a value with 300 list elements cost {full}`, 0)
	end
end

local function badValues()
	for index, mutation in BAD_FIELDS do
		local value = Samples.Full() :: any
		value[mutation[1]] = mutation[2]
		local ok, problem = pcall(encodeSend, value)
		if ok or not string.find(tostring(problem), mutation[3], 1, true) then
			local outcome = if ok then "it was encoded" else tostring(problem)
			error(`case {index}, {mutation[1]}: expected "{mutation[3]}", and {outcome}`, 0)
		end
	end
	Check.Throws("Edge.Everything", encodeSend, setmetatable(Samples.Full() :: any, {}))
	Check.Throws("Edge.Everything", encodeSend, nil)
	local missing = Samples.Full() :: any
	missing.inner = nil
	Check.Throws("Edge.Inner", encodeSend, missing)
end

local function rotations()
	local frames = {
		CFrame.identity,
		CFrame.new(10, -20, 30) * CFrame.Angles(0.3, -1.2, 2),
		CFrame.Angles(math.pi, 0, 0),
		CFrame.Angles(0, math.pi, 0),
		CFrame.Angles(0, 0, math.pi),
		CFrame.fromAxisAngle(Vector3.new(1, 1, 1).Unit, 3.1),
		CFrame.fromAxisAngle(Vector3.new(-1, 2, 0.5).Unit, 1e-4),
		CFrame.new(1e6, -1e6, 0.001) * CFrame.Angles(-3, 0.1, 0.2),
	}
	for index, frame in frames do
		Wire.WriteCFrame(SCRATCH, 0, "frame", frame)
		Check.Same(Wire.ReadCFrame(SCRATCH, 0), frame, `rotation {index}`)
	end

	local scaled = CFrame.new(1, 2, 3, 2, 0, 0, 0, 2, 0, 0, 0, 2)
	Wire.WriteCFrame(SCRATCH, 0, "frame", scaled)
	Check.Same(Wire.ReadCFrame(SCRATCH, 0), CFrame.new(1, 2, 3), "a scaled matrix")

	-- A rotation that is not a number must not be sent as no rotation.
	local nan = 0 / 0
	local broken = CFrame.new(1, 2, 3, nan, nan, nan, nan, nan, nan, nan, nan, nan)
	Check.Throws("finite components", Wire.WriteCFrame, SCRATCH, 0, "frame", broken)
	Check.Throws("finite components", Wire.WriteCFrame, SCRATCH, 0, "frame", CFrame.new(nan, 0, 0))

	Wire.WriteCFrame(SCRATCH, 0, "frame", CFrame.identity)
	buffer.writef32(SCRATCH, 12, 4)
	local ok, problem = pcall(Wire.ReadCFrame, SCRATCH, 0)
	Check.Equal(ok, false, "a rotation longer than pi")
	Check.Equal(problem, Wire.Malformed, "the failure")
end

local function stamps()
	local decode = EdgeMessages.DecodeStamped :: any
	local function encoded(paint: BrickColor, moment: DateTime): string
		return bytes(EdgeMessages.EncodeStamped(SCRATCH, FRAME_HEADER, paint, moment))
	end
	Check.Equal(
		encoded(BrickColor.new("Bright red"), DateTime.fromUnixTimestampMillis(1)),
		"15 00 00 00 00 00 00 00 f0 3f",
		"a BrickColor and a DateTime"
	)
	local finish, paint, moment = decode(SCRATCH, FRAME_HEADER, FRAME_HEADER + 10)
	Check.Equal(finish, FRAME_HEADER + 10, "where the payload ends")
	Check.Equal(paint, BrickColor.new("Bright red"), "the color")
	Check.Equal(moment.UnixTimestampMillis, 1, "the time")

	-- The ends of what a DateTime holds: the years 1400 and 9999.
	for _, millis in { -17987443200000, 253402300799999 } do
		encoded(BrickColor.new("White"), DateTime.fromUnixTimestampMillis(millis))
		local _, _, limit = decode(SCRATCH, FRAME_HEADER, FRAME_HEADER + 10)
		Check.Equal(limit.UnixTimestampMillis, millis, "a time at the end of the range")
	end

	local function refused(what: string, write: () -> ())
		encoded(BrickColor.new("White"), DateTime.fromUnixTimestampMillis(0))
		write()
		local ok, problem = pcall(decode, SCRATCH, FRAME_HEADER, FRAME_HEADER + 10)
		Check.Equal(ok, false, what)
		Check.Equal(problem, Wire.Malformed, `{what}, the failure`)
	end
	refused("a number that names no color", function()
		buffer.writeu16(SCRATCH, FRAME_HEADER, 65535)
	end)
	for _, millis in { 0 / 0, math.huge, 0.5, -17987443200001, 253402300800000 } do
		refused(`a time of {millis} milliseconds`, function()
			buffer.writef64(SCRATCH, FRAME_HEADER + 2, millis)
		end)
	end
end

local function collections()
	local decode = EdgeMessages.DecodeTallied :: any
	local encode = EdgeMessages.EncodeTallied :: any
	local function encoded(scores: any, seen: any): string
		return bytes(encode(SCRATCH, FRAME_HEADER, scores, seen))
	end
	-- One entry each, since the order of more is Luau's to choose. The count of a map
	-- that can hold more than 255 entries is two bytes.
	Check.Equal(encoded({ ab = -2 }, nil), "01 00 02 61 62 fe ff 00", "a map of one entry")
	Check.Equal(encoded({}, nil), "00 00 00", "an empty map")

	local scores = {}
	for index = 1, 300 do
		scores[`k{index}`] = index - 150
	end
	local seen = { [0] = true, [3] = true, [9] = true }
	local frameEnd = encode(SCRATCH, FRAME_HEADER, scores, seen)
	local finish, gotScores, gotSeen = decode(SCRATCH, FRAME_HEADER, frameEnd)
	Check.Equal(finish, frameEnd, "where the payload ends")
	Check.Same(gotScores, scores, "a map at its bound")
	Check.Same(gotSeen, seen, "a set")

	scores.k301 = 0
	Check.Throws("a map of at most 300 entries", encode, SCRATCH, FRAME_HEADER, scores, nil)
	Check.Throws("Edge.Scores", encode, SCRATCH, FRAME_HEADER, setmetatable({}, {}), nil)
	Check.Throws("Edge.Scores key", encode, SCRATCH, FRAME_HEADER, { ninechars = 1 }, nil)
	Check.Throws("Edge.Scores key", encode, SCRATCH, FRAME_HEADER, { 1, 2 }, nil)
	Check.Throws("Edge.Scores[]", encode, SCRATCH, FRAME_HEADER, { a = 1.5 }, nil)
	Check.Throws("a set of 2 to 4 elements", encode, SCRATCH, FRAME_HEADER, {}, { [3] = true })
	Check.Throws(
		"a set of 2 to 4 elements",
		encode,
		SCRATCH,
		FRAME_HEADER,
		{},
		{ [1] = true, [2] = true, [3] = true, [4] = true, [5] = true }
	)
	Check.Throws("Edge.Seen key", encode, SCRATCH, FRAME_HEADER, {}, { [3] = true, [10] = true })
	Check.Throws("Edge.Seen[]", encode, SCRATCH, FRAME_HEADER, {}, { [3] = true, [4] = false })

	local function refused(what: string, payload: string)
		buffer.writestring(SCRATCH, FRAME_HEADER, payload)
		local ok, problem = pcall(decode, SCRATCH, FRAME_HEADER, FRAME_HEADER + #payload)
		Check.Equal(ok, false, what)
		Check.Equal(problem, Wire.Malformed, `{what}, the failure`)
	end
	refused("a key written twice", "\2\0\1a\1\0\1a\2\0\0")
	refused("a count beyond its bound", "\45\1\0")
	refused("a count beyond the bytes that are left", "\44\1\0")
	refused("a set below its bound", "\0\0\1\1\3")
	refused("a set element written twice", "\0\0\1\2\3\3")
	refused("a set element out of range", "\0\0\1\2\3\10")
end

return function()
	Harness.Case("maps and sets are bounded, checked and free of repeated keys", collections)
	Harness.Case("a BrickColor and a DateTime are written whole and checked when read", stamps)
	Harness.Case("the codecs write the bytes the wire format describes", vectors)
	Harness.Case("every type survives encoding and decoding", roundTrips)
	Harness.Case("a frame cut short anywhere is malformed", truncation)
	Harness.Case("a damaged frame fails only as malformed or over cost", damage)
	Harness.Case("decode cost is charged for what a value holds beyond its minimum", decodeCost)
	Harness.Case("encoders name the field they refuse", badValues)
	Harness.Case("a CFrame keeps its rotation", rotations)
end
