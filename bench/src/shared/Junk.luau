--!strict

-- Buffers for the malformed workloads.

local POOL_SIZE = 64
local MAX_LENGTH = 256
local SEED = 20261214

-- Buffers that no encoder produced. Half are random bytes of random length. The other half are
-- the same with up to four small leading bytes, which a decoder may take for a message ID or a
-- count.
local function random(): { buffer }
	local generator = Random.new(SEED)
	local buffers = table.create(POOL_SIZE) :: { buffer }
	for index = 1, POOL_SIZE do
		local length = generator:NextInteger(0, MAX_LENGTH)
		local junk = buffer.create(length)
		for offset = 0, length - 1 do
			buffer.writeu8(junk, offset, generator:NextInteger(0, 255))
		end
		if index % 2 == 0 then
			for offset = 0, math.min(length, 4) - 1 do
				buffer.writeu8(junk, offset, generator:NextInteger(0, 5))
			end
		end
		buffers[index] = junk
	end
	return buffers
end

-- Every proper prefix of each packet, thinned evenly when there are more than the pool holds.
-- The packets must each hold one message, so that no prefix is a valid packet itself.
local function truncated(packets: { buffer }): { buffer }
	local cuts: { buffer } = {}
	for _, packet in packets do
		for length = 1, buffer.len(packet) - 1 do
			local cut = buffer.create(length)
			buffer.copy(cut, 0, packet, 0, length)
			table.insert(cuts, cut)
		end
	end
	if #cuts <= POOL_SIZE then
		return cuts
	end

	local pool = table.create(POOL_SIZE) :: { buffer }
	for index = 1, POOL_SIZE do
		pool[index] = cuts[math.floor((index - 1) * #cuts / POOL_SIZE) + 1]
	end
	return pool
end

return table.freeze({
	Random = random,
	Truncated = truncated,
})
