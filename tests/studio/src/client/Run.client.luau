--!strict
-- Answers the server's test driver: each call names a step and this client runs it.

local ReplicatedStorage = game:GetService("ReplicatedStorage")

local Steps = require(script.Parent.Steps)

local control = ReplicatedStorage:WaitForChild("TestControl") :: RemoteFunction
local ready = ReplicatedStorage:WaitForChild("TestReady") :: RemoteEvent

local function traceback(problem: unknown): string
	return debug.traceback(tostring(problem), 2)
end

control.OnClientInvoke = function(step: string, ...: any): ...any
	local run = Steps[step]
	if not run then
		return false, `there is no step named {step}`
	end
	return xpcall(run :: any, traceback, ...)
end

ready:FireServer()
