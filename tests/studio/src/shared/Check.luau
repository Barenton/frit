--!strict
-- Assertions for the Studio tests. A failed check throws a message that names what differed.

-- Positions are f32. Rotations are promised to within this angle.
local POSITION_TOLERANCE = 1e-4
local ROTATION_TOLERANCE_RADIANS = 1e-5

local function describe(value: unknown): string
	if typeof(value) == "buffer" then
		return `a buffer of {buffer.len(value :: buffer)} bytes`
	elseif type(value) == "string" then
		return string.format("%q", value)
	end
	return tostring(value)
end

local function equal(actual: unknown, expected: unknown, what: string)
	if actual ~= expected then
		error(`{what}: expected {describe(expected)}, got {describe(actual)}`, 0)
	end
end

local function colorBytes(color: Color3): string
	return string.format(
		"%d,%d,%d",
		math.floor(color.R * 255 + 0.5),
		math.floor(color.G * 255 + 0.5),
		math.floor(color.B * 255 + 0.5)
	)
end

-- Compares two values the way the wire preserves them: exactly, except that a Color3 is
-- compared by its bytes and a CFrame within what an axis and angle in f32 can hold.
local function same(actual: any, expected: any, what: string)
	local kind = typeof(expected)
	if typeof(actual) ~= kind then
		error(`{what}: expected {describe(expected)}, got {describe(actual)}`, 0)
	end
	if kind == "table" then
		for key, value in expected do
			same(actual[key], value, `{what}.{key}`)
		end
		for key, value in actual do
			if expected[key] == nil then
				error(`{what}.{key}: unexpected {describe(value)}`, 0)
			end
		end
	elseif kind == "buffer" then
		if buffer.tostring(actual) ~= buffer.tostring(expected) then
			error(`{what}: the bytes differ`, 0)
		end
	elseif kind == "Color3" then
		equal(colorBytes(actual), colorBytes(expected), what)
	elseif kind == "DateTime" then
		equal(actual.UnixTimestampMillis, expected.UnixTimestampMillis, what)
	elseif kind == "CFrame" then
		for _, axis in { "X", "Y", "Z" } do
			local got, wanted = actual.Position[axis], expected.Position[axis]
			-- A comparison with a value that is not a number is false, so this is
			-- written to fail on one.
			if
				not (math.abs(got - wanted) <= POSITION_TOLERANCE * math.max(1, math.abs(wanted)))
			then
				error(`{what}: position {axis} is {got}, expected {wanted}`, 0)
			end
		end
		-- `ToAxisAngle` takes the angle from a single-precision cosine, which cannot tell
		-- angles under about 0.0005 radians apart.
		local _, _, _, m00, m01, m02, m10, m11, m12, m20, m21, m22 = (
			actual.Rotation:Inverse() * expected.Rotation
		):GetComponents()
		local sine = math.sqrt((m21 - m12) ^ 2 + (m02 - m20) ^ 2 + (m10 - m01) ^ 2) / 2
		local angle = math.atan2(sine, (m00 + m11 + m22 - 1) / 2)
		if not (angle <= ROTATION_TOLERANCE_RADIANS) then
			error(`{what}: the rotation is {angle} radians from the one expected`, 0)
		end
	elseif actual ~= expected then
		error(`{what}: expected {describe(expected)}, got {describe(actual)}`, 0)
	end
end

-- Calls the function and checks that it throws a message containing `fragment`.
local function throws(fragment: string, callback: (...any) -> ...any, ...: any)
	local ok, problem = pcall(callback, ...)
	if ok then
		error(`expected an error containing "{fragment}", and nothing was thrown`, 0)
	end
	if not string.find(tostring(problem), fragment, 1, true) then
		error(`expected an error containing "{fragment}", got: {problem}`, 0)
	end
end

-- A list of values of different types, which a table constructor alone is not typed as.
local function list(...: any): { any }
	return { ... }
end

local function hex(b: buffer, first: number, last: number): string
	local parts = table.create(last - first)
	for offset = first, last - 1 do
		table.insert(parts, string.format("%02x", buffer.readu8(b, offset)))
	end
	return table.concat(parts, " ")
end

return table.freeze({
	Equal = equal,
	Same = same,
	Throws = throws,
	Hex = hex,
	List = list,
})
