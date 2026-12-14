--!strict

local ReplicatedStorage = game:GetService("ReplicatedStorage")
local ServerScriptService = game:GetService("ServerScriptService")

local Subject = require(ReplicatedStorage.Bench.Subject)

local REMOTES: { Subject.RemoteSpec } = {
	{ Folder = "FritBench", Name = "Reliable", Reliable = true },
	{ Folder = "FritBench", Name = "Unreliable", Reliable = false },
}

local function load(): Subject.Loaded
	local network: any = require(ServerScriptService.Generated.Frit)
	local loaded = Subject.Adapt(network.Bench, network.Flush, "Server")
	loaded.StartAsync = network.Start
	return loaded
end

return table.freeze({
	Name = "Frit",
	Remotes = REMOTES,
	OwnsRemotes = true,
	Load = load,
})
