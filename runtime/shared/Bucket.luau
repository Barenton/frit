--!strict
-- A token bucket. It starts full and refills continuously up to its burst.

export type Bucket = {
	Tokens: number,
	Rate: number,
	Burst: number,
	UpdatedAt: number,
}

-- How far short of a charge the tokens may be. A refill is a sum of products, and after
-- exactly the time one token takes it can land just under it.
local TOLERANCE = 1e-6

local function new(ratePerSecond: number, burst: number, now: number): Bucket
	return {
		Tokens = burst,
		Rate = ratePerSecond,
		Burst = burst,
		UpdatedAt = now,
	}
end

local function available(bucket: Bucket, now: number): number
	local elapsed = now - bucket.UpdatedAt
	if elapsed > 0 then
		bucket.Tokens = math.min(bucket.Burst, bucket.Tokens + elapsed * bucket.Rate)
		bucket.UpdatedAt = now
	end
	return bucket.Tokens
end

-- A refused charge takes nothing.
local function take(bucket: Bucket, amount: number, now: number): boolean
	local tokens = bucket.Tokens
	local elapsed = now - bucket.UpdatedAt
	if elapsed > 0 then
		tokens = math.min(bucket.Burst, tokens + elapsed * bucket.Rate)
		bucket.UpdatedAt = now
	end
	if tokens + TOLERANCE < amount then
		bucket.Tokens = tokens
		return false
	end
	bucket.Tokens = math.max(0, tokens - amount)
	return true
end

-- For a charge that `available` has already shown to fit.
local function spend(bucket: Bucket, amount: number)
	bucket.Tokens = math.max(0, bucket.Tokens - amount)
end

return table.freeze({
	new = new,
	Available = available,
	Take = take,
	Spend = spend,
})
