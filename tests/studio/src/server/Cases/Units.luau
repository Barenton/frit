--!strict
-- The runtime's parts on their own: the token bucket, the send queue, the batch and the
-- dispatcher.

local ReplicatedStorage = game:GetService("ReplicatedStorage")

local Tests = ReplicatedStorage.Tests
local runtime = ReplicatedStorage["Edge Shared"].network.Runtime

local Batch = require(runtime.Batch)
local Bucket = require(runtime.Bucket)
local Check = require(Tests.Check)
local Dispatch = require(runtime.Dispatch)
local Harness = require(script.Parent.Parent.Harness)
local Outbox = require(runtime.Outbox)

local FRAME_HEADER = 4
local MODEL_STEPS = 2000

local function frame(id: number, payloadSize: number): buffer
	local b = buffer.create(FRAME_HEADER + payloadSize)
	buffer.writeu16(b, 0, id)
	buffer.writeu16(b, 2, payloadSize)
	for offset = FRAME_HEADER, FRAME_HEADER + payloadSize - 1 do
		buffer.writeu8(b, offset, (id + offset) % 256)
	end
	return b
end

local function push(outbox: Outbox.Outbox, id: number, payloadSize: number, cost: number): string
	local b = frame(id, payloadSize)
	Outbox.Push(outbox, b, buffer.len(b), cost)
	return buffer.tostring(b)
end

local function limits(bytes: number, frames: number, cost: number): Outbox.PacketLimits
	return { Bytes = bytes, Frames = frames, Cost = cost }
end

local function packetSize(packet: buffer?): number
	return if packet then buffer.len(packet) else -1
end

local function bucket()
	local tokens = Bucket.new(10, 20, 100)
	Check.Equal(Bucket.Take(tokens, 20, 100), true, "a full bucket holds its burst")
	Check.Equal(Bucket.Take(tokens, 1, 100), false, "an empty bucket")
	Check.Equal(Bucket.Available(tokens, 100.5), 5, "half a second of refill")
	Check.Equal(Bucket.Take(tokens, 6, 100.5), false, "a charge over what is there")
	Check.Equal(Bucket.Available(tokens, 100.5), 5, "a refused charge takes nothing")
	Check.Equal(Bucket.Take(tokens, 5, 100.5), true, "a charge of exactly what is there")
	Check.Equal(Bucket.Available(tokens, 1000), 20, "refill stops at the burst")
	Check.Equal(Bucket.Available(tokens, 900), 20, "a clock that goes back changes nothing")
	Bucket.Spend(tokens, 50)
	Check.Equal(Bucket.Available(tokens, 1000), 0, "spending never goes below zero")
end

local function packets()
	local outbox = Outbox.new()
	for id = 1, 3 do
		push(outbox, id, 100, 5)
	end
	Check.Equal(Outbox.Bytes(outbox), 312, "queued bytes")
	Check.Equal(packetSize((Outbox.Take(outbox, limits(250, 99, 99), 1000))), 208, "the byte limit")
	Check.Equal(packetSize((Outbox.Take(outbox, limits(250, 99, 99), 1000))), 104, "the rest")
	Check.Equal((Outbox.Take(outbox, limits(250, 99, 99), 1000)), nil, "an empty queue")

	for id = 1, 5 do
		push(outbox, id, 0, 5)
	end
	Check.Equal(packetSize((Outbox.Take(outbox, limits(999, 2, 99), 1000))), 8, "the frame limit")
	Check.Equal(packetSize((Outbox.Take(outbox, limits(999, 99, 10), 1000))), 8, "the cost limit")
	Check.Equal((Outbox.Take(outbox, limits(999, 99, 99), 3)), nil, "an allowance under one frame")
	Check.Equal(outbox.Messages, 1, "a refused take removes nothing")
	Check.Equal(packetSize((Outbox.Take(outbox, limits(999, 99, 99), 4))), 4, "an exact allowance")
	Check.Equal(Outbox.Bytes(outbox), 0, "bytes after the last take")
end

-- Random pushes and takes against a plain list of the frames that should come out, and of
-- the instances each of them refers to.
local function queueModel()
	local random = Random.new(7)
	local outbox = Outbox.new()
	local expected: { string } = {}
	local costs: { number } = {}
	local owed: { { Instance } } = {}
	local pool: { Instance } = {}
	for index = 1, 8 do
		pool[index] = Instance.new("Folder")
	end
	local taken = 0

	for step = 1, MODEL_STEPS do
		if random:NextInteger(1, 3) > 1 then
			local cost = random:NextInteger(0, 9)
			table.insert(expected, push(outbox, step % 65536, random:NextInteger(0, 700), cost))
			table.insert(costs, cost)
			local references: { Instance } = {}
			for _ = 1, math.max(0, random:NextInteger(-3, 3)) do
				table.insert(references, pool[random:NextInteger(1, #pool)])
			end
			Outbox.Attach(outbox, references)
			table.insert(owed, references)
		else
			local bound = limits(
				random:NextInteger(4, 3000),
				random:NextInteger(1, 8),
				random:NextInteger(0, 30)
			)
			local allowance = random:NextInteger(0, 3000)
			local packet, references = Outbox.Take(outbox, bound, allowance)
			local nextFrame = expected[taken + 1]
			if not packet then
				local fits = nextFrame ~= nil
					and #nextFrame <= math.min(bound.Bytes, allowance)
					and costs[taken + 1] <= bound.Cost
				if fits then
					error(`step {step}: nothing was taken, and the next frame fits`, 0)
				end
				continue
			end
			local text = buffer.tostring(packet)
			local cursor = 1
			local frames = 0
			local cost = 0
			local wanted: { Instance } = {}
			while cursor <= #text do
				taken += 1
				frames += 1
				cost += costs[taken]
				table.move(owed[taken], 1, #owed[taken], #wanted + 1, wanted)
				local want = expected[taken]
				if string.sub(text, cursor, cursor + #want - 1) ~= want then
					error(`step {step}: frame {taken} came out changed or out of order`, 0)
				end
				cursor += #want
			end
			if
				#text > math.min(bound.Bytes, allowance)
				or frames > bound.Frames
				or cost > bound.Cost
			then
				error(`step {step}: a packet of {#text} bytes, {frames} frames, cost {cost}`, 0)
			end
			if #wanted == 0 then
				Check.Equal(references, nil, `step {step}: a packet that refers to nothing`)
			else
				Check.Same(references, wanted, `step {step}: the instances of a packet`)
			end
		end
		Check.Equal(outbox.Messages, #expected - taken, `step {step}: queued messages`)
	end
end

local function lists()
	local first, entry = Dispatch.Add(Dispatch.Empty, function() end, "one")
	local second, other = Dispatch.Add(first, function() end, "two")
	Check.Equal(#Dispatch.Empty, 0, "the empty list")
	Check.Equal(#first, 1, "a list is not changed by adding to it")
	Check.Equal(#second, 2, "the new list")
	Check.Equal(table.isfrozen(second), true, "lists are frozen")
	local third = Dispatch.Remove(second, entry)
	Check.Equal(#second, 2, "a list is not changed by removing from it")
	Check.Equal(third[1], other, "what is left")
	Check.Equal(Dispatch.Remove(third, entry), third, "removing what is not there")
end

local function slots()
	local seen: { string } = {}
	local waiting: { thread } = {}
	local _, quick = Dispatch.Add(Dispatch.Empty, function(...: any)
		table.insert(seen, table.concat({ ... }, ","))
	end, "quick")
	local _, slow = Dispatch.Add(Dispatch.Empty, function(tag: string)
		table.insert(waiting, coroutine.running())
		local resumedWith = coroutine.yield()
		table.insert(seen, `{tag}:{resumedWith}`)
	end, "slow")
	local _, broken = Dispatch.Add(Dispatch.Empty, function()
		error("expected by the test")
	end, "A test callback")

	local all = Dispatch.NewSlots(2, os.clock)
	local one = Dispatch.NewSlots(1, os.clock)
	Check.Equal(Dispatch.Run(quick, all, one, "a", 1), true, "a callback that returns")
	Check.Equal(seen[1], "a,1", "its arguments")
	Check.Equal(all.Count + one.Count, 0, "slots after it returned")

	Check.Equal(Dispatch.Run(slow, all, one, "first"), true, "a callback that waits")
	Check.Equal(all.Count + one.Count, 2, "slots while it waits")
	Check.Equal(Dispatch.Run(quick, all, one, "b"), false, "a full per-player limit")
	Check.Equal(Dispatch.Run(slow, all, nil, "second"), true, "another one that waits")
	Check.Equal(Dispatch.Run(quick, all, nil, "c"), false, "a full instance limit")
	Check.Equal(#seen, 1, "refused callbacks did not run")

	-- A thread that is reused must not hand one call's arguments to another.
	task.spawn(waiting[2], "x")
	task.spawn(waiting[1], "y")
	Check.Equal(seen[2], "second:x", "the second waiter")
	Check.Equal(seen[3], "first:y", "the first waiter")
	Check.Equal(all.Count + one.Count, 0, "slots after both finished")

	Check.Equal(Dispatch.Run(broken, all, one), true, "a callback that throws still started")
	Check.Equal(Dispatch.Run(broken, all, one), true, "and starts again")
	Check.Equal(broken.Errors, 2, "its errors are counted")
	Check.Equal(all.Count + one.Count, 0, "slots after it threw")
	Check.Equal(Dispatch.Run(quick, all, one, "d"), true, "the next callback")
	Check.Equal(seen[4], "d", "ran")

	-- A callback whose thread is cancelled while it waits cannot give its slots back.
	table.clear(waiting)
	Check.Equal(Dispatch.Run(slow, all, one, "third"), true, "a callback that will be cancelled")
	task.cancel(waiting[1])
	-- The full limits above were searched a moment ago, and a search is due once a second.
	all.SweptAt, one.SweptAt = -math.huge, -math.huge
	Check.Equal(Dispatch.Run(quick, all, one, "e"), true, "its slots are found again")
	Check.Equal(seen[5], "e", "the callback after it ran")
	Check.Equal(all.Count + one.Count, 0, "slots after a cancelled callback")
	Check.Equal(next(all.Waiting) == nil and next(one.Waiting) == nil, true, "nothing is kept")

	-- The idle thread itself can be closed by code that kept it.
	local idle: thread? = nil
	local _, keeper = Dispatch.Add(Dispatch.Empty, function()
		idle = coroutine.running()
	end, "keeper")
	Check.Equal(Dispatch.Run(keeper, all, one), true, "a callback that keeps its thread")
	coroutine.close(idle :: thread)
	Check.Equal(Dispatch.Run(quick, all, one, "f"), true, "a call after the idle thread closed")
	Check.Equal(seen[6], "f", "still ran")
	Check.Equal(all.Count + one.Count, 0, "slots after it")
end

local function batches()
	local batch = Batch.new(64, true)
	Check.Equal(buffer.len(batch.Data), 128, "room for a frame behind a full packet")
	local first = frame(1, 6)
	local second = frame(2, 20)
	Batch.Push(batch, first, 10, 3)
	Batch.Push(batch, second, 24, 4)
	Check.Equal(batch.Size, 34, "bytes held")
	Check.Equal(batch.Messages, 2, "frames held")
	Check.Equal(batch.Cost, 7, "their cost")
	Check.Equal(
		buffer.tostring(Batch.Take(batch)),
		buffer.tostring(first) .. buffer.tostring(second),
		"the packet"
	)
	Check.Equal(batch.Size + batch.Messages + batch.Cost, 0, "nothing is held after a take")

	-- Generated code encodes a frame behind what is held. When it does not fit beside it,
	-- what is held is taken and the frame is kept.
	Batch.Push(batch, second, 24, 4)
	Batch.Push(batch, second, 24, 4)
	local third = frame(3, 30)
	buffer.copy(batch.Data, batch.Size, third, 0, 34)
	local start = batch.Size
	Check.Equal(buffer.len(Batch.Take(batch)), 48, "the packet before a frame that did not fit")
	Batch.KeepLast(batch, start, start + 34, 9)
	Check.Equal(batch.Messages, 1, "the frame that was kept")
	Check.Equal(batch.Cost, 9, "its cost")
	Check.Equal(buffer.tostring(Batch.Take(batch)), buffer.tostring(third), "its bytes")

	Batch.Push(batch, first, 10, 3)
	Batch.Discard(batch)
	Check.Equal(batch.Size + batch.Messages + batch.Cost, 0, "nothing is held after a discard")
end

local function jobs()
	local all = Dispatch.NewSlots(4, os.clock)
	local one = Dispatch.NewSlots(4, os.clock)
	local ran = 0
	Check.Equal(
		Dispatch.Work(function()
			ran += 1
		end, all, one),
		true,
		"a job that returns has finished"
	)
	Check.Equal(next(all.Waiting) == nil and next(one.Waiting) == nil, true, "and waits on nothing")

	local waiting: thread? = nil
	local function waits()
		all.Count += 1
		one.Count += 1
		waiting = coroutine.running()
		coroutine.yield()
		all.Count -= 1
		one.Count -= 1
		all.Waiting[coroutine.running()] = nil
		one.Waiting[coroutine.running()] = nil
		ran += 10
	end
	Check.Equal(Dispatch.Work(waits, all, one), false, "a job that yields has not")
	local held = waiting :: thread
	Check.Equal(all.Waiting[held], one, "its thread is recorded with the other slots it holds")
	Check.Equal(one.Waiting[held], all, "in both sets")
	Check.Equal(
		Dispatch.Work(function()
			ran += 1
		end, all, one),
		true,
		"another job runs while it waits"
	)
	task.spawn(held)
	Check.Equal(ran, 12, "the job that waited went on")
	Check.Equal(all.Count + one.Count, 0, "slots after it")
	Check.Equal(next(all.Waiting) == nil and next(one.Waiting) == nil, true, "nothing is kept")

	-- A job that is cancelled while it waits cannot give its slots back.
	Check.Equal(Dispatch.Work(waits, all, nil), false, "a job that will be cancelled")
	one.Count -= 1
	task.cancel(waiting :: thread)
	all.Count = all.Limit
	all.SweptAt = -math.huge
	Check.Equal(Dispatch.Reclaim(all), true, "its slot is found again")
	Check.Equal(all.Count, all.Limit - 1, "and given back")
	all.Count = 0

	-- The idle thread can be closed by code that kept it.
	local idle: thread? = nil
	Dispatch.Work(function()
		idle = coroutine.running()
	end, all, nil)
	coroutine.close(idle :: thread)
	Check.Equal(
		Dispatch.Work(function()
			ran += 100
		end, all, nil),
		true,
		"a job after the idle thread closed"
	)
	Check.Equal(ran, 112, "still ran")
end

return function()
	Harness.Case("a bucket refills at its rate and refuses without charging", bucket)
	Harness.Case("a packet stops at the byte, frame, cost and allowance limits", packets)
	Harness.Case("the queue returns every frame once and in order", queueModel)
	Harness.Case("listener lists are replaced, not changed", lists)
	Harness.Case("in-flight limits hold while a callback waits", slots)
	Harness.Case("a batch keeps a frame that did not fit for the next packet", batches)
	Harness.Case("a job runs in a pooled thread and is remembered while it waits", jobs)
end
