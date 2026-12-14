--!strict

local ReplicatedStorage = game:GetService("ReplicatedStorage")

local Subject = require(ReplicatedStorage.Bench.Subject)

local REMOTES: { Subject.RemoteSpec } = {
	{ Name = "BENCH_BLINK_BLINK_RELIABLE_REMOTE", Reliable = true },
	{ Name = "BENCH_BLINK_BLINK_UNRELIABLE_REMOTE", Reliable = false },
}

local function load(): Subject.Loaded
	local generated: any = require(ReplicatedStorage.Generated.Blink)
	return Subject.Adapt(generated, generated.StepReplication, "Client")
end

return table.freeze({
	Name = "Blink",
	Remotes = REMOTES,
	Load = load,
})
