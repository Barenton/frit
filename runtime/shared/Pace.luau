--!strict
-- What the client may send by itself: as much as the server is sure to take, since what the
-- server refuses is lost. The server refuses unreliable packets before they use up what it
-- keeps for the reliable ones, so only those count here.

local Outbox = require(script.Parent.Outbox)

export type Budget = {
	PerSecond: number,
	-- What the server's bucket holds, what it keeps of that for reliable packets, and what the
	-- client's bucket holds.
	Burst: number,
	Kept: number,
	Paced: number,
}
export type Budgets = { Packets: Budget, Bytes: Budget, Messages: Budget, DecodeCost: Budget }
export type Pace = {
	Budgets: Budgets,
	Limits: Outbox.PacketLimits,
	Packets: number,
	Bytes: number,
	Messages: number,
	DecodeCost: number,
	RefilledAt: number,
	-- What `Next` returns.
	NextLimits: Outbox.PacketLimits,
}

-- The two sides' clocks and their rounding differ, so the client counts its time a little
-- short. Otherwise it could find a token before the server has it.
local CLOCK_RATE = 0.999

local function new(budgets: Budgets, limits: Outbox.PacketLimits, now: number): Pace
	return {
		Budgets = budgets,
		Limits = limits,
		Packets = budgets.Packets.Paced,
		Bytes = budgets.Bytes.Paced,
		Messages = budgets.Messages.Paced,
		DecodeCost = budgets.DecodeCost.Paced,
		RefilledAt = now,
		NextLimits = table.clone(limits),
	}
end

local function refilled(budget: Budget, tokens: number, seconds: number): number
	return math.min(budget.Paced, tokens + seconds * budget.PerSecond)
end

local function refill(pace: Pace, now: number)
	local seconds = (now - pace.RefilledAt) * CLOCK_RATE
	if seconds > 0 then
		local budgets = pace.Budgets
		pace.RefilledAt = now
		pace.Packets = refilled(budgets.Packets, pace.Packets, seconds)
		pace.Bytes = refilled(budgets.Bytes, pace.Bytes, seconds)
		pace.Messages = refilled(budgets.Messages, pace.Messages, seconds)
		pace.DecodeCost = refilled(budgets.DecodeCost, pace.DecodeCost, seconds)
	end
end

-- The limits of the next packet, or nil when the server might not take one yet.
local function next(pace: Pace): Outbox.PacketLimits?
	if pace.Packets < 1 then
		return nil
	end
	local limits = pace.Limits
	local nextLimits = pace.NextLimits
	nextLimits.Bytes = math.min(limits.Bytes, math.floor(pace.Bytes))
	nextLimits.Frames = math.min(limits.Frames, math.floor(pace.Messages))
	nextLimits.Cost = math.min(limits.Cost, math.floor(pace.DecodeCost))
	return nextLimits
end

-- A flush by hand sends more than there is. The debt goes as far as it takes to empty the
-- server's bucket, which then has as much time to fill again.
local function spent(budget: Budget, tokens: number, amount: number): number
	return math.max(budget.Paced - budget.Burst, tokens - amount)
end

-- Charges a packet that was sent.
local function spend(pace: Pace, bytes: number, messages: number, cost: number)
	local budgets = pace.Budgets
	pace.Packets = spent(budgets.Packets, pace.Packets, 1)
	pace.Bytes = spent(budgets.Bytes, pace.Bytes, bytes)
	pace.Messages = spent(budgets.Messages, pace.Messages, messages)
	pace.DecodeCost = spent(budgets.DecodeCost, pace.DecodeCost, cost)
end

return table.freeze({
	new = new,
	Refill = refill,
	Next = next,
	Spend = spend,
})
