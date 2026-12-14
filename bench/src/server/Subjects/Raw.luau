--!strict

local ReplicatedStorage = game:GetService("ReplicatedStorage")

local Messages = require(ReplicatedStorage.Bench.Messages)
local Subject = require(ReplicatedStorage.Bench.Subject)

local FOLDER_NAME = "BENCH_RAW"

local function noop() end

-- One remote per message, with the arguments passed as they are.
local function load(): Subject.Loaded
	local folder = Instance.new("Folder")
	folder.Name = FOLDER_NAME

	local loaded: Subject.Loaded = { Flush = noop, Fire = {}, FireAll = {}, On = {} }
	for _, name in Messages.Order do
		local message = Messages.ByName[name]
		local remote: any = if message.Reliable
			then Instance.new("RemoteEvent")
			else Instance.new("UnreliableRemoteEvent")
		remote.Name = name
		remote.Parent = folder

		if message.From == "Server" then
			loaded.Fire[name] = function(player: Player, ...: any)
				remote:FireClient(player, ...)
			end
			loaded.FireAll[name] = function(...: any)
				remote:FireAllClients(...)
			end
		else
			loaded.On[name] = function(listener: (...any) -> ())
				remote.OnServerEvent:Connect(listener)
			end
		end
	end

	folder.Parent = ReplicatedStorage
	return loaded
end

return table.freeze({
	Name = "Raw",
	Remotes = {} :: { Subject.RemoteSpec },
	Load = load,
})
