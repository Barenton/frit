--!strict
-- Starts listeners and callbacks, each in its own thread, and bounds how many can be
-- waiting on a yield at once.

local Counters = require(script.Parent.Counters)
local Report = require(script.Parent.Report)

export type Callback = (...any) -> ()

export type Entry = {
	Callback: Callback,
	Connected: boolean,
	Errors: number,
	Name: string,
	-- What it is called for, a message or a callback's function, and where its errors are
	-- counted under that name.
	Source: string,
	Failures: Counters.Counts,
}

-- Lists are replaced, never changed, so a dispatch that holds one sees a fixed set.
export type List = { Entry }

export type Slots = {
	Count: number,
	Limit: number,
	-- The most there were when a job was left waiting.
	Peak: number,
	-- The threads of callbacks that have yielded, each with the other slots it holds, or
	-- with these when it holds no other.
	Waiting: { [thread]: Slots },
	SweptAt: number,
	Clock: () -> number,
}

-- A full set of slots is searched for cancelled threads no more often than this.
local SWEEP_SECONDS = 1

local EMPTY = table.freeze({}) :: List

local idleThread: thread? = nil
local idleJobThread: thread? = nil

local function newSlots(limit: number, clock: () -> number): Slots
	return {
		Count = 0,
		Limit = limit,
		Peak = 0,
		Waiting = {},
		SweptAt = -math.huge,
		Clock = clock,
	}
end

-- Gives back the slots of callbacks whose thread was closed while it waited. Nothing runs
-- in a thread that `task.cancel` or `coroutine.close` ends, so it cannot do this itself.
-- Returns whether a slot is free afterwards.
local function reclaim(slots: Slots): boolean
	local now = slots.Clock()
	if now - slots.SweptAt < SWEEP_SECONDS then
		return slots.Count < slots.Limit
	end
	slots.SweptAt = now
	for thread, other in slots.Waiting do
		if coroutine.status(thread) == "dead" then
			slots.Waiting[thread] = nil
			slots.Count -= 1
			if other ~= slots then
				other.Waiting[thread] = nil
				other.Count -= 1
			end
		end
	end
	return slots.Count < slots.Limit
end

local function add(
	list: List,
	callback: Callback,
	name: string,
	source: string,
	failures: Counters.Counts
): (List, Entry)
	local entry: Entry = {
		Callback = callback,
		Connected = true,
		Errors = 0,
		Name = name,
		Source = source,
		Failures = failures,
	}
	local nextList = table.clone(list)
	table.insert(nextList, entry)
	return table.freeze(nextList), entry
end

local function remove(list: List, entry: Entry): List
	local index = table.find(list, entry)
	if not index then
		return list
	end
	local nextList = table.clone(list)
	table.remove(nextList, index)
	return table.freeze(nextList)
end

-- Reports a callback's error: the first with its traceback, the rest as a count.
local function failed(entry: Entry, problem: unknown)
	entry.Errors += 1
	Counters.Add(entry.Failures, entry.Source)
	if entry.Errors == 1 then
		Report.Log(`{entry.Name} failed:\n{problem}`)
	else
		Report.Count(`{entry.Name} failed again`)
	end
end

local function invoke(thread: thread, entry: Entry, slots: Slots, ...: any)
	local ok, problem = xpcall(entry.Callback :: any, debug.traceback :: any, ...)
	slots.Count -= 1
	slots.Waiting[thread] = nil
	if not ok then
		failed(entry, problem)
	end
end

local function worker()
	local thread = coroutine.running()
	while true do
		idleThread = thread
		invoke(thread, coroutine.yield())
	end
end

-- A worker that has run up to its first wait.
local function newWorker(): thread
	local thread = coroutine.create(worker)
	coroutine.resume(thread)
	return thread
end

-- Starts the callback unless the limit is reached. A callback that returns without yielding
-- has given its slot back by the time this returns.
local function run(entry: Entry, slots: Slots, ...: any): boolean
	if slots.Count >= slots.Limit and not reclaim(slots) then
		return false
	end
	slots.Count += 1

	local thread = idleThread or newWorker()
	idleThread = nil
	-- Resuming the worker directly costs less than half of what `task.spawn` does. The
	-- callback still has a thread to itself: when it yields, the scheduler resumes it.
	if not coroutine.resume(thread, entry, slots, ...) then
		-- The idle worker was closed by code that had kept its thread.
		thread = newWorker()
		idleThread = nil
		coroutine.resume(thread, entry, slots, ...)
	end
	if idleThread ~= thread then
		-- The callback yielded. Its thread is remembered so that its slot can be found
		-- again if it never returns here.
		slots.Waiting[thread] = slots
	end
	return true
end

local function jobWorker()
	local thread = coroutine.running()
	while true do
		idleJobThread = thread
		local job: () -> () = coroutine.yield()
		job()
	end
end

-- A job worker that has run up to its first wait.
local function newJobWorker(): thread
	local thread = coroutine.create(jobWorker)
	coroutine.resume(thread)
	return thread
end

-- Runs a job in a pooled thread and returns whether it finished. A transport delivers a
-- packet this way: the job calls one listener after another itself, taking a slot around
-- each, so a packet costs one switch of thread and not one for each message. A job that
-- has not finished is waiting in a listener that yielded. Its thread is recorded as holding
-- one of each of the slots given, which the job gives back when the listener returns. The
-- job catches what listeners throw, so an error that leaves it is the transport's own.
local function work(job: () -> (), slots: Slots, playerSlots: Slots?): boolean
	local thread = idleJobThread or newJobWorker()
	if coroutine.status(thread) ~= "suspended" then
		-- Code that had kept the idle worker's thread closed it.
		thread = newJobWorker()
	end
	idleJobThread = nil
	local ok, problem = coroutine.resume(thread, job)
	if not ok then
		error(debug.traceback(thread, tostring(problem)), 0)
	end
	if idleJobThread == thread then
		return true
	end
	slots.Waiting[thread] = playerSlots or slots
	slots.Peak = math.max(slots.Peak, slots.Count)
	if playerSlots then
		playerSlots.Waiting[thread] = slots
	end
	return false
end

return table.freeze({
	Empty = EMPTY,
	NewSlots = newSlots,
	Reclaim = reclaim,
	Add = add,
	Remove = remove,
	Run = run,
	Work = work,
	Failed = failed,
})
