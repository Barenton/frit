--!strict
-- State and checks shared by the generated codecs.
--
-- An encoder writes one frame into the scratch buffer and throws when a value does not fit
-- the schema. A decoder reads from a packet and calls `Fail` when the bytes are not a valid
-- message, which unwinds to the transport's protected call.
--
-- Instances cannot be written into a buffer. An encoder adds each one a frame refers to
-- to `References`, which the transport sends beside the packet, and a decoder takes them
-- from the array that arrived in the order the frames were written.

export type Failure = "Malformed" | "OverCost"

-- A frame is a 4-byte header and at most 65,535 bytes of payload.
local SCRATCH_SIZE = 65539
local MAX_ROTATION = 3.1416

local MALFORMED = table.freeze({ Failure = "Malformed" })
local OVER_COST = table.freeze({ Failure = "OverCost" })

local scratch = buffer.create(SCRATCH_SIZE)
local cost = 0
local costLimit = math.huge
local lastCharge = 0

local NO_REFERENCES = table.freeze({} :: { unknown })

local outgoing: { Instance } = {}
local incoming = NO_REFERENCES
local incomingNext = 1

local function describe(value: unknown): string
	local kind = typeof(value)
	if kind == "number" or kind == "boolean" or kind == "nil" then
		return tostring(value)
	elseif kind == "string" then
		return `a string of {#(value :: string)} bytes`
	elseif kind == "buffer" then
		return `a buffer of {buffer.len(value :: buffer)} bytes`
	end
	return `a value of type {kind}`
end

local function invalid(what: string, expected: string, value: unknown): never
	error(`{what}: expected {expected}, got {describe(value)}`, 0)
end

local function fail(): never
	error(MALFORMED, 0)
end

local function resetCost(limit: number)
	cost = 0
	lastCharge = 0
	costLimit = limit
end

-- Charges decode cost before the value it pays for is created.
local function charge(amount: number)
	lastCharge = amount
	cost += amount
	if cost > costLimit then
		error(OVER_COST, 0)
	end
end

local function getCost(): number
	return cost
end

-- Starts a count for an encoder, which has no limit.
local function clearCost()
	cost = 0
	costLimit = math.huge
end

-- What a decoder charged. It lifts the decoder's limit, so that an encoder that charges
-- without clearing the count first is never refused.
local function takeCost(): number
	costLimit = math.huge
	return cost
end

local function getLastCharge(): number
	return lastCharge
end

-- The length of a table used as an array. Its positive numeric keys must be exactly 1 to
-- that length.
local function arrayLength(
	what: string,
	value: unknown,
	minimum: number,
	maximum: number,
	expected: string
): number
	if type(value) ~= "table" or getmetatable(value :: any) ~= nil then
		return invalid(what, expected, value)
	end
	local length = #(value :: { unknown })
	local seen = 0
	for key in value :: { [unknown]: unknown } do
		if type(key) == "number" and key > 0 then
			if key > length or key % 1 ~= 0 then
				error(`{what}: expected {expected}, got a table with the key {key}`, 0)
			end
			seen += 1
		end
	end
	if seen ~= length then
		error(`{what}: expected {expected}, got a table with holes`, 0)
	end
	if length < minimum or length > maximum then
		error(`{what}: expected {expected}, got {length} elements`, 0)
	end
	return length
end

local function writeCFrame(b: buffer, offset: number, what: string, value: unknown)
	if typeof(value) ~= "CFrame" then
		invalid(what, "a CFrame", value)
	end
	local frame = (value :: CFrame):Orthonormalize()
	local px, py, pz, m00, m01, m02, m10, m11, m12, m20, m21, m22 = frame:GetComponents()

	local w, x, y, z
	local trace = m00 + m11 + m22
	if trace > 0 then
		local s = 2 * math.sqrt(trace + 1)
		w, x, y, z = s / 4, (m21 - m12) / s, (m02 - m20) / s, (m10 - m01) / s
	elseif m00 > m11 and m00 > m22 then
		local s = 2 * math.sqrt(1 + m00 - m11 - m22)
		w, x, y, z = (m21 - m12) / s, s / 4, (m01 + m10) / s, (m02 + m20) / s
	elseif m11 > m22 then
		local s = 2 * math.sqrt(1 + m11 - m00 - m22)
		w, x, y, z = (m02 - m20) / s, (m01 + m10) / s, s / 4, (m12 + m21) / s
	else
		local s = 2 * math.sqrt(1 + m22 - m00 - m11)
		w, x, y, z = (m10 - m01) / s, (m02 + m20) / s, (m12 + m21) / s, s / 4
	end
	if w < 0 then
		w, x, y, z = -w, -x, -y, -z
	end

	local rx, ry, rz = 0, 0, 0
	local length = math.sqrt(x * x + y * y + z * z)
	if length > 0 then
		local scale = 2 * math.atan2(length, w) / length
		rx, ry, rz = x * scale, y * scale, z * scale
	end

	buffer.writef32(b, offset, px)
	buffer.writef32(b, offset + 4, py)
	buffer.writef32(b, offset + 8, pz)
	buffer.writef32(b, offset + 12, rx)
	buffer.writef32(b, offset + 16, ry)
	buffer.writef32(b, offset + 20, rz)

	-- A sum of finite numbers is finite, and anything else is not. The quaternion is in
	-- it because a rotation that is not a number leaves the three angles at zero.
	local sum = px + py + pz + rx + ry + rz + w + x + y + z
	if sum - sum ~= 0 then
		error(`{what}: expected a CFrame with finite components`, 0)
	end
end

local function clearReferences()
	table.clear(outgoing)
end

local function writeReference(what: string, value: unknown, class: string?)
	if typeof(value) ~= "Instance" or (class and not (value :: Instance):IsA(class)) then
		invalid(what, if class then `an instance of class {class}` else "an instance", value)
	end
	table.insert(outgoing, value :: Instance)
end

-- Gives the decoders the array that came with a packet, or nothing to forget the last one.
local function setReferences(references: { unknown }?)
	incoming = references or NO_REFERENCES
	incomingNext = 1
end

-- The next instance of the packet, or nil when the receiver does not have it. The engine
-- leaves a hole in the array for one that has not replicated or no longer exists.
local function readReference(class: string?): Instance?
	local value = incoming[incomingNext]
	incomingNext += 1
	if value == nil then
		return nil
	end
	if typeof(value) ~= "Instance" or (class and not (value :: Instance):IsA(class)) then
		fail()
	end
	return value :: Instance
end

-- The caller has checked that 24 bytes are there.
local function readCFrame(b: buffer, offset: number): CFrame
	local px = buffer.readf32(b, offset)
	local py = buffer.readf32(b, offset + 4)
	local pz = buffer.readf32(b, offset + 8)
	local rx = buffer.readf32(b, offset + 12)
	local ry = buffer.readf32(b, offset + 16)
	local rz = buffer.readf32(b, offset + 20)

	local sum = px + py + pz + rx + ry + rz
	if sum - sum ~= 0 then
		fail()
	end
	local angle = math.sqrt(rx * rx + ry * ry + rz * rz)
	if angle > MAX_ROTATION then
		fail()
	end
	if angle == 0 then
		return CFrame.new(px, py, pz)
	end
	local ax, ay, az = rx / angle, ry / angle, rz / angle
	local axisSum = ax + ay + az
	if axisSum - axisSum ~= 0 then
		fail()
	end
	return CFrame.fromAxisAngle(Vector3.new(ax, ay, az), angle) + Vector3.new(px, py, pz)
end

return table.freeze({
	Scratch = scratch,
	Malformed = MALFORMED,
	OverCost = OVER_COST,
	Invalid = invalid,
	Fail = fail,
	ResetCost = resetCost,
	Charge = charge,
	Cost = getCost,
	ClearCost = clearCost,
	TakeCost = takeCost,
	LastCharge = getLastCharge,
	ArrayLength = arrayLength,
	WriteCFrame = writeCFrame,
	ReadCFrame = readCFrame,
	References = outgoing,
	ClearReferences = clearReferences,
	WriteReference = writeReference,
	SetReferences = setReferences,
	ReadReference = readReference,
})
