--!strict
-- The reliable queue for one recipient. Frames are kept back to back in the order they
-- were accepted, so a packet is a slice of the queue. The instances that frames refer to
-- are queued in the same order, and a packet takes the ones its frames added.

export type Outbox = {
	Data: buffer,
	Head: number,
	Tail: number,
	-- For each queued frame, its decode cost as a u32 and then how many instances it
	-- refers to as a u16.
	Costs: buffer,
	First: number,
	Messages: number,
	-- The decode cost of every queued frame together.
	Cost: number,
	-- The instances the queued frames refer to, from `FirstReference` to `LastReference`.
	-- The places before them are empty, so that a queue which never drains does not keep
	-- what it has sent.
	References: { Instance },
	FirstReference: number,
	LastReference: number,
}

export type PacketLimits = {
	Bytes: number,
	Frames: number,
	Cost: number,
}

local INITIAL_BYTES = 1024
local INITIAL_MESSAGES = 64
local ENTRY = 6

local function new(): Outbox
	return {
		Data = buffer.create(INITIAL_BYTES),
		Head = 0,
		Tail = 0,
		Costs = buffer.create(INITIAL_MESSAGES * ENTRY),
		First = 0,
		Messages = 0,
		Cost = 0,
		References = {},
		FirstReference = 1,
		LastReference = 0,
	}
end

local function bytes(outbox: Outbox): number
	return outbox.Tail - outbox.Head
end

-- The size of the first queued frame. The queue has to hold one.
local function nextBytes(outbox: Outbox): number
	return 4 + buffer.readu16(outbox.Data, outbox.Head + 2)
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

	local costEnd = (outbox.First + outbox.Messages) * ENTRY
	if costEnd + ENTRY > buffer.len(outbox.Costs) then
		outbox.Costs = reserve(outbox.Costs, outbox.First * ENTRY, costEnd, ENTRY)
		outbox.First = 0
		costEnd = outbox.Messages * ENTRY
	end
	buffer.writeu32(outbox.Costs, costEnd, cost)
	buffer.writeu16(outbox.Costs, costEnd + 4, 0)
	outbox.Messages += 1
	outbox.Cost += cost
end

-- Queues the instances the frame pushed last refers to. A frame's payload is at most
-- 65,535 bytes and a reference takes one, so the count fits.
local function attach(outbox: Outbox, references: { Instance })
	local count = #references
	if count == 0 then
		return
	end
	table.move(references, 1, count, outbox.LastReference + 1, outbox.References)
	outbox.LastReference += count
	buffer.writeu16(outbox.Costs, (outbox.First + outbox.Messages - 1) * ENTRY + 4, count)
end

-- Removes the first `count` queued instances and returns them.
local function detach(outbox: Outbox, count: number): { Instance }
	local queued = outbox.References
	local first = outbox.FirstReference
	local last = first + count - 1
	local references = table.move(queued, first, last, 1, {})
	local left = outbox.LastReference - last
	if last >= left then
		outbox.References = table.move(queued, last + 1, outbox.LastReference, 1, {})
		outbox.FirstReference = 1
		outbox.LastReference = left
	else
		for index = first, last do
			queued[index] = nil :: any
		end
		outbox.FirstReference = last + 1
	end
	return references
end

-- Removes and returns the next packet: as many frames from the front as the receiver's
-- limits and the byte allowance permit. Returns nil when no frame fits. The second value
-- is the instances the packet's frames refer to, when there are any.
local function take(
	outbox: Outbox,
	limits: PacketLimits,
	allowance: number
): (buffer?, { Instance }?)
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
		local count = outbox.LastReference - outbox.FirstReference + 1
		if count == 0 then
			return packet, nil
		end
		return packet, detach(outbox, count)
	end

	local size = 0
	local frames = 0
	local cost = 0
	local cursor = outbox.Head
	local costCursor = outbox.First * ENTRY
	local referenceCount = 0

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
		referenceCount += buffer.readu16(costs, costCursor + 4)
		costCursor += ENTRY
	end
	if frames == 0 then
		return nil, nil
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
	if referenceCount == 0 then
		return packet, nil
	end
	return packet, detach(outbox, referenceCount)
end

return table.freeze({
	new = new,
	Bytes = bytes,
	NextBytes = nextBytes,
	Push = push,
	Attach = attach,
	Take = take,
})
