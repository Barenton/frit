--!strict
-- The unreliable frames held for one packet. Generated code encodes a frame at `Size` and
-- moves `Size` past it, so a frame that fits is added without a call into the runtime. When
-- the last frame is of the same message and that message has one size, it adds the payload
-- alone and lengthens that frame into a run.

export type Batch = {
	-- Whether frames may be added. Its owner clears this when it stops sending.
	Open: boolean,
	-- Two packets long, so that a frame can be encoded behind a full packet.
	Data: buffer,
	Size: number,
	Messages: number,
	-- The decode cost of the frames together.
	Cost: number,
	-- The message ID of the last frame and where that frame starts, or -1 when nothing may
	-- join it. Whatever adds a frame sets both.
	Run: number,
	RunAt: number,
}

local function new(packetBytes: number, open: boolean): Batch
	return {
		Open = open,
		Data = buffer.create(packetBytes * 2),
		Size = 0,
		Messages = 0,
		Cost = 0,
		Run = -1,
		RunAt = 0,
	}
end

local function discard(batch: Batch)
	batch.Size = 0
	batch.Messages = 0
	batch.Cost = 0
	batch.Run = -1
end

-- Removes and returns what is held, as a packet.
local function take(batch: Batch): buffer
	local size = batch.Size
	local packet = buffer.create(size)
	buffer.copy(packet, 0, batch.Data, 0, size)
	batch.Size = 0
	batch.Messages = 0
	batch.Cost = 0
	batch.Run = -1
	return packet
end

-- Copies one frame of `size` bytes from the start of `source`. The caller has checked that
-- it fits beside what is held.
local function push(batch: Batch, source: buffer, size: number, cost: number)
	local start = batch.Size
	buffer.copy(batch.Data, start, source, 0, size)
	batch.Run = buffer.readu16(source, 0)
	batch.RunAt = start
	batch.Size = start + size
	batch.Messages += 1
	batch.Cost += cost
end

-- Keeps only the frame that was encoded from `start` to `finish`, behind frames that have
-- been taken.
local function keepLast(batch: Batch, start: number, finish: number, cost: number)
	buffer.copy(batch.Data, 0, batch.Data, start, finish - start)
	batch.Size = finish - start
	batch.Messages = 1
	batch.Cost = cost
	batch.Run = buffer.readu16(batch.Data, 0)
	batch.RunAt = 0
end

return table.freeze({
	new = new,
	Discard = discard,
	Take = take,
	Push = push,
	KeepLast = keepLast,
})
