--!strict
-- What a transport counts for `Network.Counters`. The tables belong to the transport,
-- because a test build has one copy of this module for both sides.

-- Counts by reason or by name. One that is absent is 0.
export type Counts = { [string]: number }
export type Traffic = { Packets: number, Bytes: number, Messages: number }
export type Flushes = { Count: number, Seconds: number, PeakSeconds: number }

local function newTraffic(): Traffic
	return { Packets = 0, Bytes = 0, Messages = 0 }
end

local function newFlushes(): Flushes
	return { Count = 0, Seconds = 0, PeakSeconds = 0 }
end

local function add(counts: Counts, key: string)
	counts[key] = (counts[key] or 0) + 1
end

-- Adds every count in `from` to the one of the same name in `into`.
local function merge(into: Counts, from: Counts)
	for key, count in from do
		into[key] = (into[key] or 0) + count
	end
end

-- Records a flush that sent something.
local function timed(flushes: Flushes, seconds: number)
	flushes.Count += 1
	flushes.Seconds += seconds
	flushes.PeakSeconds = math.max(flushes.PeakSeconds, seconds)
end

return table.freeze({
	NewTraffic = newTraffic,
	NewFlushes = newFlushes,
	Add = add,
	Merge = merge,
	Timed = timed,
})
