--!strict

local ReplicatedStorage = game:GetService("ReplicatedStorage")

local Messages = require(ReplicatedStorage.Bench.Messages)
local Subject = require(ReplicatedStorage.Bench.Subject)

local FOLDER_NAME = "BENCH_RAW"
local WAIT_SECONDS = 30

local function noop() end

local function load(): Subject.Loaded
	local folder = ReplicatedStorage:WaitForChild(FOLDER_NAME, WAIT_SECONDS)
	assert(folder, "raw remotes did not replicate")

	local loaded: Subject.Loaded = { Flush = noop, Fire = {}, FireAll = {}, On = {} }
	for _, name in Messages.Order do
		local remote: any = folder:WaitForChild(name, WAIT_SECONDS)
		assert(remote, `raw remote {name} did not replicate`)

		if Messages.ByName[name].From == "Client" then
			loaded.Fire[name] = function(...: any)
				remote:FireServer(...)
			end
			loaded.FireAll[name] = noop
		else
			loaded.On[name] = function(listener: (...any) -> ())
				remote.OnClientEvent:Connect(listener)
			end
		end
	end
	return loaded
end

return table.freeze({
	Name = "Raw",
	Remotes = {} :: { Subject.RemoteSpec },
	Load = load,
})
