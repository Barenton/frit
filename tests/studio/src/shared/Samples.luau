--!strict
-- Values both sides of a test build for themselves, so that only the event under test
-- carries them. Each call builds a new value, so a test can change its copy.

local ReplicatedStorage = game:GetService("ReplicatedStorage")

local CombatTypes = require(ReplicatedStorage.Shared.network.Types.Combat)
local EdgeTypes = require(ReplicatedStorage["Edge Shared"].network.Types.Edge)
local InventoryTypes = require(ReplicatedStorage.Shared.network.Types.Inventory)
local ScaleTypes = require(ReplicatedStorage.ScaleShared.network.Types.Scale)

-- The scale fixture's wide struct and wide variant cycle through this many field types.
local CYCLE = 13
local WIDE_FIELDS = 128
local BIG_FIELDS = 40

local function pattern(size: number, seed: number): buffer
	local b = buffer.create(size)
	for offset = 0, size - 1 do
		buffer.writeu8(b, offset, (offset * 31 + seed) % 256)
	end
	return b
end

local function inner(): EdgeTypes.Inner
	return { a = 7, b = -5, typeof = true, buffer = buffer.fromstring("abcd") }
end

-- Every field at or near a bound, every optional present, every variant used.
local function full(): EdgeTypes.Everything
	local list = table.create(300) :: { number }
	local modes: { EdgeTypes.Mode } = { "Off", "On" }
	for index = 1, 300 do
		list[index] = (index * 219) % 65536
	end
	return {
		flag = true,
		small = -128,
		medium = 32767,
		wide = 4294967295,
		precise = 1 / 3,
		bounded = -1.5,
		ratio = 0.15625,
		name = "h\u{e9}llo w\u{f6}rld \u{1F600}",
		blob = pattern(1024, 5),
		at = Vector3.new(1.5, -2.25, 1e6),
		plane = Vector2.new(-0.5, 8),
		tint = Color3.fromRGB(12, 200, 255),
		frame = CFrame.new(10, -20, 30) * CFrame.Angles(0.3, -1.2, 2),
		paint = BrickColor.new("Bright red"),
		moment = DateTime.fromUnixTimestampMillis(1765670400123),
		mode = "Auto",
		inner = inner(),
		shape = { kind = "Box", size = Vector2.new(3, 4), limit = 65535 },
		maybe = { a = 255, b = 5, typeof = false, buffer = pattern(16, 9) },
		list = list,
		grid = { { 1, 2, 3 }, { 4, 5, 255 } },
		names = { "a", "bb", "", "dddddddd" },
		shapes = {
			{ kind = "Circle", radius = 0 },
			{ kind = "Empty" },
			{ kind = "Box", size = Vector2.new(0, -1), limit = 0 },
			{ kind = "Circle", radius = 2.5 },
		},
		modes = modes,
		offset = 1,
		value = 2,
		limit = 255,
		counts = { [0] = 1, [1] = 0, [65535] = 4294967295 },
		tags = { [""] = true, a = true, ["twelve chars"] = true, ["h\u{e9}"] = true },
		byMode = { Off = inner(), On = inner(), Auto = inner() },
		tagSets = { { a = true }, { b = true, c = true } },
	}
end

-- Every optional absent, every length at its minimum.
local function minimal(): EdgeTypes.Everything
	return {
		flag = false,
		small = 0,
		medium = -32768,
		wide = 0,
		precise = -0.5,
		bounded = 1.5,
		ratio = 0,
		name = "x",
		blob = buffer.create(0),
		at = Vector3.zero,
		plane = Vector2.zero,
		tint = Color3.new(0, 0, 0),
		frame = CFrame.identity,
		paint = BrickColor.new("White"),
		moment = DateTime.fromUnixTimestampMillis(0),
		mode = "Off",
		inner = inner(),
		shape = { kind = "Empty" },
		maybe = nil,
		list = {},
		grid = { { 0, 0, 0 }, { 0, 0, 0 } },
		names = nil,
		shapes = {},
		modes = nil,
		offset = 0,
		value = 0,
		limit = 0,
		counts = {},
		tags = { x = true },
		byMode = nil,
		tagSets = {},
	}
end

local function items(): { InventoryTypes.Item }
	return {
		{
			stack = { item = 42, amount = 999 },
			rarity = "Epic",
			label = "abc",
			tint = Color3.fromRGB(255, 0, 128),
		},
		{
			stack = { item = 4294967295, amount = 1 },
			rarity = "Common",
			label = nil,
			tint = Color3.fromRGB(1, 2, 3),
		},
	}
end

local function effects(): { CombatTypes.Effect }
	return {
		{ kind = "Heal", amount = 5 },
		{ kind = "Damage", amount = 65535, critical = true, source = 9 },
		{ kind = "Damage", amount = 0, critical = false, source = nil },
		{ kind = "Clear" },
	}
end

local function snapshots(): { CombatTypes.Snapshot }
	return {
		{ entity = 1, at = CFrame.new(1, 2, 3), charge = 0, stance = "Idle" },
		{
			entity = 65535,
			at = CFrame.new(-4, 5, 6) * CFrame.Angles(1, 0.5, -2),
			charge = 1,
			stance = "Guard",
		},
	}
end

-- The value of the field at `index` of a struct whose fields cycle through the types.
-- Every number is one that f32 holds exactly.
local function cycled(index: number): any
	local kind = index % CYCLE
	if kind == 0 then
		return index % 2 == 0
	elseif kind == 1 then
		return index - 64
	elseif kind == 2 then
		return index / 4
	elseif kind == 3 then
		return `s{index}`
	elseif kind == 4 then
		return pattern(index % 5, index)
	elseif kind == 5 then
		return Vector3.new(index, 0.5, -index)
	elseif kind == 6 then
		return Vector2.new(index, -0.25)
	elseif kind == 7 then
		return Color3.fromRGB(index, 255 - index, 7)
	elseif kind == 8 then
		return CFrame.new(index, 2, 3) * CFrame.Angles(index / 50, 0.5, 0)
	elseif kind == 9 then
		return "B"
	elseif kind == 10 then
		return { a = index, b = "in" }
	elseif kind == 11 then
		return if index % 2 == 0 then index else nil
	end
	return { index, index + 1 }
end

local function wide(): ScaleTypes.Wide
	local value: { [string]: any } = {}
	for index = 0, WIDE_FIELDS - 1 do
		value[string.format("f%03d", index)] = cycled(index)
	end
	return value :: any
end

local function many(): ScaleTypes.Many
	local value: { [string]: any } = { kind = "Big" }
	for index = 0, BIG_FIELDS - 1 do
		value[string.format("g%02d", index)] = cycled(index)
	end
	return value :: any
end

local SAMPLES: { [string]: () -> EdgeTypes.Everything } = {
	Full = full,
	Minimal = minimal,
}

local function byName(name: string): EdgeTypes.Everything
	return SAMPLES[name]()
end

return table.freeze({
	Full = full,
	Minimal = minimal,
	ByName = byName,
	Inner = inner,
	Pattern = pattern,
	Items = items,
	Effects = effects,
	Snapshots = snapshots,
	Wide = wide,
	Many = many,
})
