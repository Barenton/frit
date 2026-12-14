--!strict

local CFrameRoundTrip = require(script.CFrameRoundTrip)
local Lifecycle = require(script.Lifecycle)
local SendTiming = require(script.SendTiming)
local UnreliableSize = require(script.UnreliableSize)

-- Checks of engine behavior that the specification depends on. They run in Studio, against
-- the real engine, and are separate from the benchmark workloads.

export type Request = { Probe: string, Step: string }

-- `requestAsync` runs one step of a probe on the client and returns what it answered.
local function runServerAsync(
	player: Player,
	requestAsync: (request: Request) -> any
): { [string]: any }
	local function stepper(probe: string): (step: string) -> any
		return function(step: string)
			return requestAsync({ Probe = probe, Step = step })
		end
	end

	return {
		CFrameRoundTrip = CFrameRoundTrip.Run(),
		UnreliableSize = UnreliableSize.ServerAsync(player, stepper("UnreliableSize")),
		SendTiming = SendTiming.ServerAsync(player, stepper("SendTiming")),
		-- Last, because the client leaves at the end of it.
		Lifecycle = Lifecycle.ServerAsync(player, stepper("Lifecycle")),
	}
end

local function runClientAsync(request: Request): any
	if request.Probe == "UnreliableSize" then
		return UnreliableSize.ClientAsync(request.Step)
	elseif request.Probe == "Lifecycle" then
		return Lifecycle.ClientAsync(request.Step)
	elseif request.Probe == "SendTiming" then
		return SendTiming.ClientAsync(request.Step)
	end
	return false
end

return table.freeze({
	RunServerAsync = runServerAsync,
	RunClientAsync = runClientAsync,
})
