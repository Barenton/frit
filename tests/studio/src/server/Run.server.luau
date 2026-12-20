--!strict
-- Runs the cases and reports their results. Started with StudioTestService, it ends the
-- test with the results as JSON. Played by hand, it prints them.

local HttpService = game:GetService("HttpService")
local LogService = game:GetService("LogService")
local ReplicatedStorage = game:GetService("ReplicatedStorage")
local ServerStorage = game:GetService("ServerStorage")
local StudioTestService = game:GetService("StudioTestService")

local Check = require(ReplicatedStorage.Tests.Check)
local DomainsCases = require(script.Parent.Cases.Domains)
local EdgeCases = require(script.Parent.Cases.Edge)
local GameCases = require(script.Parent.Cases.Game)
local Harness = require(script.Parent.Harness)
local HostileCases = require(script.Parent.Cases.Hostile)
local LifecycleCases = require(script.Parent.Cases.Lifecycle)
local RequestCases = require(script.Parent.Cases.Requests)
local ScaleCases = require(script.Parent.Cases.Scale)
local UnitCases = require(script.Parent.Cases.Units)
local WireCases = require(script.Parent.Cases.Wire)

local CLIENT_WAIT_SECONDS = 120
local RESULTS_NAME = "FritTestResults"

local logs: { string } = {}
local readyPlayers: { Player } = {}

local function expectedClients(): (number, boolean)
	local ok, arguments = pcall(StudioTestService.GetTestArgs, StudioTestService)
	if ok and type(arguments) == "table" and type(arguments.Clients) == "number" then
		return arguments.Clients, true
	end
	return 1, false
end

local function finish(fromTestService: boolean)
	local results = Harness.Results()
	local failed = 0
	for _, result in results do
		if not result.Passed then
			failed += 1
		end
	end
	print(`[FritTest] {#results - failed} passed, {failed} failed`)

	local json = HttpService:JSONEncode(results)
	local value = Instance.new("StringValue")
	value.Name = RESULTS_NAME
	value.Value = json
	value.Parent = ServerStorage
	if fromTestService then
		StudioTestService:EndTest(json)
	end
end

local function main()
	LogService.MessageOut:Connect(function(message: string)
		table.insert(logs, message)
	end)

	local control = Instance.new("RemoteFunction")
	control.Name = "TestControl"
	control.Parent = ReplicatedStorage
	local ready = Instance.new("RemoteEvent")
	ready.Name = "TestReady"
	ready.OnServerEvent:Connect(function(player: Player)
		table.insert(readyPlayers, player)
	end)
	ready.Parent = ReplicatedStorage

	WireCases()
	UnitCases()
	ScaleCases.Early()

	local clients, fromTestService = expectedClients()
	Harness.Case(`{clients} test clients joined`, function()
		Harness.WaitFor("the clients", function()
			return #readyPlayers >= clients
		end, CLIENT_WAIT_SECONDS)
	end)
	local mainPlayer = readyPlayers[1]
	if not mainPlayer then
		finish(fromTestService)
		return
	end
	local otherPlayer = readyPlayers[2]

	local function join(): (Harness.Client, Player)
		local before = #readyPlayers
		StudioTestService:AddPlayers(1)
		Harness.WaitFor("a new test client", function()
			return #readyPlayers > before
		end, CLIENT_WAIT_SECONDS)
		local player = readyPlayers[#readyPlayers]
		return Harness.NewClient(control, player), player
	end

	local context: Harness.Context = {
		Main = Harness.NewClient(control, mainPlayer),
		MainPlayer = mainPlayer,
		Other = if otherPlayer then Harness.NewClient(control, otherPlayer) else nil,
		OtherPlayer = otherPlayer,
		Logs = logs,
		Join = if fromTestService then join else nil,
	}

	EdgeCases(context)
	RequestCases(context)
	DomainsCases(context)

	-- A client the server refused is never answered, so its StartAsync runs out of time.
	local timedOut: { any }? = nil
	local other = context.Other
	if other then
		task.spawn(function()
			timedOut = table.pack(pcall(other, "start", "Edge"))
		end)
	end

	HostileCases.Rejection(context)
	HostileCases.Runs(context)

	-- Before the cases that destroy the network the client is waiting on.
	if other then
		Harness.Case("StartAsync gives up after its deadline", function()
			Harness.WaitFor("StartAsync to return", function()
				return timedOut ~= nil
			end, 15)
			local outcome = timedOut :: { any }
			Check.Equal(outcome[1], true, `the step ({outcome[2]})`)
			Check.Equal(outcome[2], false, "StartAsync")
			Check.Equal(outcome[3], "Timeout", "its reason")
			Check.Equal(outcome[4], "Closed", "the client's state")
		end)
	end

	-- Before the edge network is destroyed. Each brings in a client that leaves.
	LifecycleCases(context)

	-- These end by destroying both networks, which prints what each had counted.
	GameCases(context)
	-- Last of the cases with players, because the second client leaves in them.
	ScaleCases.Cases(context)
	HostileCases.Summary(context)
	finish(fromTestService)
end

main()
