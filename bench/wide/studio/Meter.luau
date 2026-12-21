--!strict
-- One build of the wide-message schema on one side, timed as the harness times a subject:
-- between a handler connected to the build's remotes before the build's own and one
-- connected after. A meter counts the messages its listeners receive and, while it is
-- measuring, takes each frame's time per message as one sample.

local ReplicatedStorage = game:GetService("ReplicatedStorage")
local RunService = game:GetService("RunService")

local ReceiveTimer = require(ReplicatedStorage.Bench.ReceiveTimer)
local Subject = require(ReplicatedStorage.Bench.Subject)
local Cases = require(script.Parent.Cases)

export type Meter = {
	Name: string,
	Network: any,
	Timer: ReceiveTimer.ReceiveTimer,
	Delivered: number,
	-- Delivered as of the last sample.
	Counted: number,
	-- The samples being taken, or nil when the meter is not measuring.
	Samples: { number }?,
}

-- Loads a build between the two halves of the bracket. `load` requires and starts it, and
-- its listeners are connected to the events in `events`.
local function new(
	name: string,
	side: ReceiveTimer.Side,
	order: ReceiveTimer.Order,
	remotes: { Subject.Remote },
	load: () -> any,
	events: { string }
): Meter
	local timer = ReceiveTimer.new(side, order, function() end)
	for _, remote in remotes do
		ReceiveTimer.ConnectBefore(timer, remote)
	end
	local network = load()
	for _, remote in remotes do
		ReceiveTimer.ConnectAfter(timer, remote)
	end

	local meter: Meter = {
		Name = name,
		Network = network,
		Timer = timer,
		Delivered = 0,
		Counted = 0,
		Samples = nil,
	}
	local function count()
		meter.Delivered += 1
	end
	for _, event in events do
		network.Wide[event].On(count)
	end
	return meter
end

-- Takes one frame's sample. Called once a frame, between packets.
local function sample(meter: Meter)
	local seconds = ReceiveTimer.TakeSeconds(meter.Timer)
	local delivered = meter.Delivered - meter.Counted
	meter.Counted = meter.Delivered
	local samples = meter.Samples
	if samples and delivered > 0 then
		table.insert(samples, seconds / delivered)
	end
end

-- Calls `send`, which has `count` messages sent to this meter, and samples every frame until
-- they have arrived or `Cases.ArrivalSeconds` have passed. Returns the samples and how many
-- arrived.
local function measureAsync(meter: Meter, count: number, send: () -> ()): ({ number }, number)
	sample(meter)
	local start = meter.Delivered
	local samples: { number } = {}
	meter.Samples = samples
	send()
	local deadline = os.clock() + Cases.ArrivalSeconds
	while meter.Delivered - start < count and os.clock() < deadline do
		RunService.Heartbeat:Wait()
	end
	-- The frame the last message arrived in has not been sampled yet.
	RunService.Heartbeat:Wait()
	meter.Samples = nil
	return samples, meter.Delivered - start
end

-- Samples every meter once a frame. Returns the connection.
local function sampleEachFrame(meters: { Meter }): RBXScriptConnection
	return RunService.Heartbeat:Connect(function()
		for _, meter in meters do
			sample(meter)
		end
	end)
end

return table.freeze({
	new = new,
	MeasureAsync = measureAsync,
	SampleEachFrame = sampleEachFrame,
})
