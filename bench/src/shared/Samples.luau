--!strict

export type Summary = {
	Count: number,
	Total: number,
	Mean: number,
	Median: number,
	P95: number,
	P99: number,
	Max: number,
}

local EMPTY = table.freeze({
	Count = 0,
	Total = 0,
	Mean = 0,
	Median = 0,
	P95 = 0,
	P99 = 0,
	Max = 0,
}) :: Summary

-- Nearest rank: the smallest value with at least `fraction` of the samples at or below it.
local function percentile(sorted: { number }, fraction: number): number
	return sorted[math.max(1, math.ceil(fraction * #sorted))]
end

local function summarize(values: { number }): Summary
	local count = #values
	if count == 0 then
		return EMPTY
	end

	local sorted = table.clone(values)
	table.sort(sorted)

	local total = 0
	for _, value in sorted do
		total += value
	end

	return {
		Count = count,
		Total = total,
		Mean = total / count,
		Median = percentile(sorted, 0.5),
		P95 = percentile(sorted, 0.95),
		P99 = percentile(sorted, 0.99),
		Max = sorted[count],
	}
end

return table.freeze({
	Summarize = summarize,
})
