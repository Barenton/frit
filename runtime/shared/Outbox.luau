--!strict
-- The reliable queue for one recipient. Frames are kept back to back in the order they
-- were accepted, so a packet is a slice of the queue.

export type Outbox = {
	Data: buffer,
	Head: number,
	Tail: number,
	-- One u32 of decode cost per queued frame.
	Costs: buffer,
	First: number,
	Messages: number,
	-- The decode cost of every queued frame together.
	Cost: number,
}

export type PacketLimits = {
	Bytes: number,
	Frames: number,
	Cost: number,
}

local INITIAL_BYTES = 1024
local INITIAL_MESSAGES = 64

local function new(): Outbox
	return {
		Data = buffer.create(INITIAL_BYTES),
		Head = 0,
		Tail = 0,
		Costs = buffer.create(INITIAL_MESSAGES * 4),
		First = 0,
		Messages = 0,
		Cost = 0,
	}
end

local function bytes(outbox: Outbox): number
	return outbox.Tail - outbox.Head
end

-- Makes room at the end of a buffer whose live part is `first` to `last`, by moving that
-- part to the front or by growing.
local function reserve(data: buffer, first: number, last: number, extra: number): buffer
	local live = last - first
	local capacity = buffer.len(data)
	local target = data
	if live + extra > capacity then
		target = buffer.create(math.max(capacity * 2, live + extra))
	end
	buffer.copy(target, 0, data, first, live)
	return target
end

-- Copies one frame of `size` bytes from the start of `source`. The caller has checked the
-- queue limits.
local function push(outbox: Outbox, source: buffer, size: number, cost: number)
	if outbox.Tail + size > buffer.len(outbox.Data) then
		outbox.Data = reserve(outbox.Data, outbox.Head, outbox.Tail, size)
		outbox.Tail -= outbox.Head
		outbox.Head = 0
	end
	buffer.copy(outbox.Data, outbox.Tail, source, 0, size)
	outbox.Tail += size

	local costEnd = (outbox.First + outbox.Messages) * 4
	if costEnd + 4 > buffer.len(outbox.Costs) then
		outbox.Costs = reserve(outbox.Costs, outbox.First * 4, costEnd, 4)
		outbox.First = 0
		costEnd = outbox.Messages * 4
	end
	buffer.writeu32(outbox.Costs, costEnd, cost)
	outbox.Messages += 1
	outbox.Cost += cost
end

-- Removes and returns the next packet: as many frames from the front as the receiver's
-- limits and the byte allowance permit. Returns nil when no frame fits.
local function take(outbox: Outbox, limits: PacketLimits, allowance: number): buffer?
	local data = outbox.Data
	local costs = outbox.Costs
	local maxBytes = math.min(limits.Bytes, allowance)
	local held = outbox.Tail - outbox.Head
	if
		held > 0
		and held <= maxBytes
		and outbox.Messages <= limits.Frames
		and outbox.Cost <= limits.Cost
	then
		-- Everything fits one packet, which is the usual case and needs no walk.
		local packet = buffer.create(held)
		buffer.copy(packet, 0, data, outbox.Head, held)
		outbox.Head = 0
		outbox.Tail = 0
		outbox.First = 0
		outbox.Messages = 0
		outbox.Cost = 0
		return packet
	end

	local size = 0
	local frames = 0
	local cost = 0
	local cursor = outbox.Head
	local costCursor = outbox.First * 4

	while frames < outbox.Messages and frames < limits.Frames do
		local frameSize = 4 + buffer.readu16(data, cursor + 2)
		local frameCost = buffer.readu32(costs, costCursor)
		if size + frameSize > maxBytes or cost + frameCost > limits.Cost then
			break
		end
		size += frameSize
		cost += frameCost
		frames += 1
		cursor += frameSize
		costCursor += 4
	end
	if frames == 0 then
		return nil
	end

	local packet = buffer.create(size)
	buffer.copy(packet, 0, data, outbox.Head, size)
	outbox.Messages -= frames
	outbox.Cost -= cost
	if outbox.Messages == 0 then
		outbox.Head = 0
		outbox.Tail = 0
		outbox.First = 0
	else
		outbox.Head = cursor
		outbox.First += frames
	end
	return packet
end

return table.freeze({
	new = new,
	Bytes = bytes,
	Push = push,
	Take = take,
})
