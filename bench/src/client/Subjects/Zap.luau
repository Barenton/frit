--!strict

local ReplicatedStorage = game:GetService("ReplicatedStorage")

local Subject = require(ReplicatedStorage.Bench.Subject)

local REMOTES: { Subject.RemoteSpec } = {
	{ Folder = "ZAP", Name = "BENCH_ZAP_RELIABLE", Reliable = true },
	{ Folder = "ZAP", Name = "BENCH_ZAP_UNRELIABLE_0", Reliable = false },
}

local function load(): Subject.Loaded
	local generated: any = require(ReplicatedStorage.Generated.Zap)
	return Subject.Adapt(generated, generated.SendEvents, "Client")
end

return table.freeze({
	Name = "Zap",
	Remotes = REMOTES,
	Load = load,
})
