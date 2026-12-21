--!strict
-- The client of the Studio wide-message benchmark: sends what the server times, and times
-- what the server sends. Does nothing outside a benchmark session.

local ReplicatedStorage = game:GetService("ReplicatedStorage")
local RunService = game:GetService("RunService")

local ReceiveTimer = require(ReplicatedStorage.Bench.ReceiveTimer)
local Subject = require(ReplicatedStorage.Bench.Subject)
local Cases = require(ReplicatedStorage.WideBench.Cases)
local Meter = require(ReplicatedStorage.WideBench.Meter)

local WAIT_SECONDS = 30

local function loadBuild(name: string, order: ReceiveTimer.Order): Meter.Meter
	local scope = ReplicatedStorage:WaitForChild(`Wide{name}`, WAIT_SECONDS)
	assert(scope, `the {name} build's remotes did not replicate`)
	local remotes: { Subject.Remote } = {
		{ Instance = scope:WaitForChild("Reliable"), Reliable = true },
		{ Instance = scope:WaitForChild("Unreliable"), Reliable = false },
	}
	local events: { string } = {}
	for _, case in Cases.List do
		if case.Direction == "Down" and not table.find(events, case.Event) then
			table.insert(events, case.Event)
		end
	end
	return Meter.new(name, "Client", order, remotes, function()
		local module = ReplicatedStorage.WideBench:FindFirstChild(`{name}Client`)
		assert(module, `there is no {name} build`)
		local network: any = (require :: any)(module)
		network.StartAsync()
		return network
	end, events)
end

local function sendAsync(meter: Meter.Meter, case: Cases.Case, frames: number)
	local fire = meter.Network.Wide[case.Event].Fire
	for _ = 1, frames do
		for _ = 1, case.Messages do
			assert(fire(table.unpack(Cases.Values, 1, case.Width)), "a message was refused")
		end
		meter.Network.Flush()
		RunService.Heartbeat:Wait()
	end
end

local function main()
	local control = ReplicatedStorage:WaitForChild(Cases.ControlName, WAIT_SECONDS)
	if not control then
		return
	end
	assert(control:IsA("RemoteEvent"), "the control is not a RemoteEvent")

	local order: ReceiveTimer.Order = ReceiveTimer.DetectOrderAsync()
	local meters: { [string]: Meter.Meter } = {}
	local list: { Meter.Meter } = {}
	for _, name in Cases.Builds do
		meters[name] = loadBuild(name, order)
		table.insert(list, meters[name])
	end
	Meter.SampleEachFrame(list)

	control.OnClientEvent:Connect(
		function(kind: string, build: string, caseIndex: number, count: number)
			local meter = meters[build]
			local case = Cases.List[caseIndex]
			if kind == "Send" then
				task.spawn(function()
					sendAsync(meter, case, count)
					control:FireServer("Sent")
				end)
			elseif kind == "Expect" then
				task.spawn(function()
					local samples, delivered = Meter.MeasureAsync(meter, count, function()
						control:FireServer("Expecting")
					end)
					control:FireServer("Samples", samples, delivered)
				end)
			end
		end
	)
	control:FireServer("Ready")
end

main()
