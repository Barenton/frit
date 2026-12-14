--!strict

local ReplicatedStorage = game:GetService("ReplicatedStorage")

local Subject = require(ReplicatedStorage.Bench.Subject)

local REMOTES: { Subject.RemoteSpec } = {
	{ Folder = "FritBench", Name = "Reliable", Reliable = true },
	{ Folder = "FritBench", Name = "Unreliable", Reliable = false },
}

local function load(): Subject.Loaded
	local network: any = require(ReplicatedStorage.Generated.Frit)
	local loaded = Subject.Adapt(network.Bench, network.Flush, "Client")
	loaded.StartAsync = function()
		local ok, reason = network.StartAsync()
		assert(ok, `Frit did not start: {reason}`)
	end
	return loaded
end

return table.freeze({
	Name = "Frit",
	Remotes = REMOTES,
	Load = load,
})
