--!strict

local ReplicatedStorage = game:GetService("ReplicatedStorage")

local Control = require(ReplicatedStorage.Bench.Control)
local Endpoint = require(ReplicatedStorage.Bench.Endpoint)
local Probes = require(ReplicatedStorage.Bench.Probes)
local StudioTestService = require(ReplicatedStorage.Bench.TestService)
local Subject = require(ReplicatedStorage.Bench.Subject)
local Workloads = require(ReplicatedStorage.Bench.Workloads)

local function main()
	local control = Control.WaitAsync()
	if control == nil then
		return
	end

	local loading = false
	local endpoint: Endpoint.Endpoint? = nil

	local function loadAsync(subjectName: string)
		local module = script.Parent.Subjects:FindFirstChild(subjectName)
		assert(module and module:IsA("ModuleScript"), `unknown subject {subjectName}`)
		local subject = (require :: any)(module) :: Subject.Subject

		local loaded = Endpoint.LoadAsync("Client", subject)
		endpoint = loaded
		Endpoint.Start(loaded)
		control:FireServer("Loaded", Control.NoRequest, Control.Loaded(loaded.LoadSeconds))
	end

	control.OnClientEvent:Connect(function(kind: Control.Kind, request: number, payload: any)
		local function reply(answer: any)
			control:FireServer("Reply", request, answer)
		end

		if kind == "Load" then
			if payload == Control.NoSubject then
				control:FireServer("Loaded", Control.NoRequest, Control.Loaded(0))
			elseif not loading then
				loading = true
				loadAsync(payload)
			end
		elseif kind == "Probe" then
			reply(Probes.RunClientAsync(payload))
		elseif kind == "Leave" then
			if StudioTestService and StudioTestService:CanLeaveTest() then
				StudioTestService:LeaveTest()
			end
		elseif endpoint == nil then
			return
		elseif kind == "Prepare" then
			Endpoint.Prepare(endpoint, Workloads.List[payload])
			reply(true)
		elseif kind == "Corpus" then
			Endpoint.SetCorpus(endpoint, payload)
			reply(true)
		elseif kind == "Phase" then
			Endpoint.SetPhase(endpoint, payload)
		elseif kind == "Measure" then
			Endpoint.SetPhase(endpoint, "Measure", payload, function()
				reply(true)
			end)
		elseif kind == "Collect" then
			reply(Endpoint.Collect(endpoint))
		end
	end)

	control:FireServer("Hello", Control.NoRequest)
end

main()
