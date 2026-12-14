--!strict

-- Measures what a CFrame's rotation loses when it is stored as an axis-angle vector of three
-- f32 values, as the wire format does, and compares ways of producing that vector.

export type EncoderReport = {
	MaxErrorRadians: number,
	MeanErrorRadians: number,
	NearHalfTurnMaxError: number,
	NearIdentityMaxError: number,
	MaxStoredLength: number,
	OverLengthBound: number,
	NotFinite: number,
}
type Encoder = (rotation: CFrame) -> (number, number, number)

local RANDOM_SAMPLES = 100000
local EDGE_AXES = 200
local SEED = 20261216
-- The decoder's bound on the stored vector's length.
local LENGTH_BOUND = 3.1416
local EDGE_OFFSETS = { 0, 1e-9, 1e-7, 1e-6, 1e-5, 1e-4, 1e-3, 1e-2 }

local scratch = buffer.create(12)

-- The engine's own conversion, used as it comes.
local function encodeEngine(rotation: CFrame): (number, number, number)
	local axis, angle = rotation:ToAxisAngle()
	return axis.X * angle, axis.Y * angle, axis.Z * angle
end

-- The engine's conversion with the axis brought back to unit length in double precision.
local function encodeEngineUnit(rotation: CFrame): (number, number, number)
	local axis, angle = rotation:ToAxisAngle()
	local x, y, z = axis.X, axis.Y, axis.Z
	local length = math.sqrt(x * x + y * y + z * z)
	if length == 0 then
		return 0, 0, 0
	end
	local scale = angle / length
	return x * scale, y * scale, z * scale
end

-- From the rotation matrix through a quaternion, choosing the largest component as the pivot
-- so that no step divides by a number near zero.
local function encodeQuaternion(rotation: CFrame): (number, number, number)
	local _, _, _, m00, m01, m02, m10, m11, m12, m20, m21, m22 = rotation:GetComponents()
	local w, x, y, z
	local trace = m00 + m11 + m22
	if trace > 0 then
		local s = math.sqrt(trace + 1) * 2
		w, x, y, z = s / 4, (m21 - m12) / s, (m02 - m20) / s, (m10 - m01) / s
	elseif m00 > m11 and m00 > m22 then
		local s = math.sqrt(1 + m00 - m11 - m22) * 2
		w, x, y, z = (m21 - m12) / s, s / 4, (m01 + m10) / s, (m02 + m20) / s
	elseif m11 > m22 then
		local s = math.sqrt(1 + m11 - m00 - m22) * 2
		w, x, y, z = (m02 - m20) / s, (m01 + m10) / s, s / 4, (m12 + m21) / s
	else
		local s = math.sqrt(1 + m22 - m00 - m11) * 2
		w, x, y, z = (m10 - m01) / s, (m02 + m20) / s, (m12 + m21) / s, s / 4
	end
	if w < 0 then
		w, x, y, z = -w, -x, -y, -z
	end

	local length = math.sqrt(x * x + y * y + z * z)
	if length == 0 then
		return 0, 0, 0
	end
	local scale = 2 * math.atan2(length, w) / length
	return x * scale, y * scale, z * scale
end

local function decode(storedX: number, storedY: number, storedZ: number): (CFrame, number)
	buffer.writef32(scratch, 0, storedX)
	buffer.writef32(scratch, 4, storedY)
	buffer.writef32(scratch, 8, storedZ)
	local x = buffer.readf32(scratch, 0)
	local y = buffer.readf32(scratch, 4)
	local z = buffer.readf32(scratch, 8)

	local length = math.sqrt(x * x + y * y + z * z)
	if length == 0 then
		return CFrame.identity, length
	end
	return CFrame.fromAxisAngle(Vector3.new(x / length, y / length, z / length), length), length
end

-- The angle between two rotations. Read from both the symmetric and the antisymmetric part of
-- the relative rotation, so that it stays accurate for angles near zero.
local function angleBetween(a: CFrame, b: CFrame): number
	local _, _, _, m00, m01, m02, m10, m11, m12, m20, m21, m22 = (a:Inverse() * b):GetComponents()
	local x, y, z = m21 - m12, m02 - m20, m10 - m01
	local sine = math.sqrt(x * x + y * y + z * z) / 2
	local cosine = (m00 + m11 + m22 - 1) / 2
	return math.atan2(sine, cosine)
end

local function measure(encode: Encoder): EncoderReport
	local random = Random.new(SEED)
	local report: EncoderReport = {
		MaxErrorRadians = 0,
		MeanErrorRadians = 0,
		NearHalfTurnMaxError = 0,
		NearIdentityMaxError = 0,
		MaxStoredLength = 0,
		OverLengthBound = 0,
		NotFinite = 0,
	}
	local finite = 0
	local totalError = 0

	-- The error is measured against the orthonormalized rotation, which is what the encoder
	-- is given and what the specification promises to reproduce.
	local function sample(rotation: CFrame): number
		local reference = rotation:Orthonormalize()
		local decoded, length = decode(encode(reference))
		local difference = angleBetween(reference, decoded)
		if difference ~= difference or length ~= length or length == math.huge then
			report.NotFinite += 1
			return 0
		end
		finite += 1
		totalError += difference
		report.MaxErrorRadians = math.max(report.MaxErrorRadians, difference)
		report.MaxStoredLength = math.max(report.MaxStoredLength, length)
		if length > LENGTH_BOUND then
			report.OverLengthBound += 1
		end
		return difference
	end

	for index = 1, RANDOM_SAMPLES do
		sample(CFrame.fromAxisAngle(random:NextUnitVector(), random:NextNumber(0, math.pi)))
		if index % 20000 == 0 then
			task.wait()
		end
	end

	local axes = { Vector3.xAxis, Vector3.yAxis, Vector3.zAxis, -Vector3.xAxis, -Vector3.yAxis }
	for _ = 1, EDGE_AXES do
		table.insert(axes, random:NextUnitVector())
	end
	for _, axis in axes do
		for _, offset in EDGE_OFFSETS do
			local nearHalf = sample(CFrame.fromAxisAngle(axis, math.pi - offset))
			report.NearHalfTurnMaxError = math.max(report.NearHalfTurnMaxError, nearHalf)
			local nearZero = sample(CFrame.fromAxisAngle(axis, offset))
			report.NearIdentityMaxError = math.max(report.NearIdentityMaxError, nearZero)
		end
	end

	report.MeanErrorRadians = totalError / math.max(finite, 1)
	return report
end

local function run(): { [string]: EncoderReport }
	return {
		Engine = measure(encodeEngine),
		EngineUnitAxis = measure(encodeEngineUnit),
		Quaternion = measure(encodeQuaternion),
	}
end

return table.freeze({
	Run = run,
})
