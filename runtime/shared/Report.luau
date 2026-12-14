--!strict
-- Counts what the transport drops or skips and prints a summary now and then. A count is
-- keyed by a reason and, where there is one, an event name. Payloads are never included.

local Protocol = require(script.Parent.Parent.Protocol)

-- Lines start with the scope, so that two instances in one place can be told apart.
local PREFIX = `[{Protocol.Scope}]`
local REPORT_INTERVAL_SECONDS = 10
local MAX_LINES = 12

local counts: { [string]: number } = {}
local pending = false
local lastReportAt = 0

local function log(text: string)
	warn(`{PREFIX} {text}`)
end

local function count(key: string)
	counts[key] = (counts[key] or 0) + 1
	pending = true
end

local function write()
	pending = false

	local keys: { string } = {}
	for key in counts do
		table.insert(keys, key)
	end
	table.sort(keys)

	local lines: { string } = {}
	for index, key in keys do
		if index > MAX_LINES then
			table.insert(lines, `and {#keys - MAX_LINES} more`)
			break
		end
		table.insert(lines, `{key}: {counts[key]}`)
	end
	table.clear(counts)
	log(`since the last report\n  {table.concat(lines, "\n  ")}`)
end

local function flush(now: number)
	if not pending or now - lastReportAt < REPORT_INTERVAL_SECONDS then
		return
	end
	lastReportAt = now
	write()
end

-- Prints what has been counted without waiting for the interval, for an instance that is
-- closing and will not flush again.
local function finish()
	if pending then
		write()
	end
end

local function reset()
	table.clear(counts)
	pending = false
end

return table.freeze({
	Count = count,
	Log = log,
	Flush = flush,
	Finish = finish,
	Reset = reset,
})
