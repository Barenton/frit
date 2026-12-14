--!strict

-- Send and arrival times are logged per tick and per packet, not per message, so that logging
-- costs the same whatever the message rate. This module joins the two logs back into one latency
-- per message, relying on reliable delivery being in order.

export type SentLog = {
	-- When each sending tick started.
	Times: { number },
	-- Messages sent in total once that tick had finished.
	Counts: { number },
}
export type ArrivalLog = {
	-- When each packet arrived.
	Times: { number },
	-- Messages delivered in total before that packet was handled.
	Counts: { number },
}

-- Latencies of messages `first` to `last`, counted from 1 in send order. Stops early at
-- `delivered`, the number that arrived.
local function match(
	sent: SentLog,
	arrivals: ArrivalLog,
	delivered: number,
	first: number,
	last: number
): { number }
	local latencies: { number } = {}
	local sentCount = #sent.Times
	local arrivalCount = #arrivals.Times
	if sentCount == 0 or arrivalCount == 0 then
		return latencies
	end

	local sentAt = 1
	local arrivedAt = 1
	for message = first, math.min(last, delivered) do
		while sentAt < sentCount and sent.Counts[sentAt] < message do
			sentAt += 1
		end
		while arrivedAt < arrivalCount and arrivals.Counts[arrivedAt + 1] < message do
			arrivedAt += 1
		end
		table.insert(latencies, arrivals.Times[arrivedAt] - sent.Times[sentAt])
	end
	return latencies
end

return table.freeze({
	Match = match,
})
