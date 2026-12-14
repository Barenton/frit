--!strict

local ReplicatedStorage = game:GetService("ReplicatedStorage")

local Subject = require(ReplicatedStorage.Bench.Subject)

local REMOTES: { Subject.RemoteSpec } = {
	{ Folder = "FritBatchedBench", Name = "Reliable", Reliable = true },
	{ Folder = "FritBatchedBench", Name = "Unreliable", Reliable = false },
}

local function load(): Subject.Loaded
	local network: any = require(ReplicatedStorage.Generated.FritBatched)
	local loaded = Subject.Adapt(network.Bench, network.Flush, "Client")
	loaded.StartAsync = function()
		local ok, reason = network.StartAsync()
		assert(ok, `FritBatched did not start: {reason}`)
	end
	return loaded
end

return table.freeze({
	Name = "FritBatched",
	Remotes = REMOTES,
	Load = load,
})
