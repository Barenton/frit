--!strict

local ReplicatedStorage = game:GetService("ReplicatedStorage")

local Subject = require(ReplicatedStorage.Bench.Subject)

local REMOTES: { Subject.RemoteSpec } = {
	{ Name = "BENCH_BLINKBLOX_BLINK_RELIABLE_REMOTE", Reliable = true },
	{ Name = "BENCH_BLINKBLOX_BLINK_UNRELIABLE_REMOTE", Reliable = false },
}

local function load(): Subject.Loaded
	local generated: any = require(ReplicatedStorage.Generated.BlinkBlox)
	return Subject.Adapt(generated, generated.StepReplication, "Client")
end

return table.freeze({
	Name = "BlinkBlox",
	Remotes = REMOTES,
	Load = load,
})
