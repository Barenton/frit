--!strict

local DataStoreService = game:GetService("DataStoreService")
local HttpService = game:GetService("HttpService")
local Players = game:GetService("Players")
local ReplicatedStorage = game:GetService("ReplicatedStorage")
local RunService = game:GetService("RunService")
local ServerStorage = game:GetService("ServerStorage")
local Workspace = game:GetService("Workspace")

local Build = require(ReplicatedStorage.Generated.Build)
local Control = require(ReplicatedStorage.Bench.Control)
local Endpoint = require(ReplicatedStorage.Bench.Endpoint)
local Messages = require(ReplicatedStorage.Bench.Messages)
local Probes = require(ReplicatedStorage.Bench.Probes)
local Runner = require(script.Parent.Runner)
local Session = require(script.Parent.Session)
local StudioTestService = require(ReplicatedStorage.Bench.TestService)
local Subject = require(ReplicatedStorage.Bench.Subject)

local PROBES_NAME = "Probes"
local PROBE_TIMEOUT_SECONDS = 90
local JOIN_TIMEOUT_SECONDS = 120
-- Clients are still loading the place when they report in.
local SETTLE_SECONDS = 5
local RESULTS_NAME = "BenchResults"
-- A longer report still goes to the results URL and to whoever started the test.
local STRING_VALUE_LIMIT = 200000
local STATUS_ATTRIBUTE = "BenchStatus"
local TURN_KEY = "Turn"

-- One of several subjects separated by commas: each server takes the next, so that
-- servers started one after another run the subjects in turn. The count is kept in the
-- results store, and without one the first subject is used.
local function subjectInTurn(subjects: string, store: string?): string
	local names = string.split(subjects, ",")
	if #names == 1 or store == nil then
		return names[1]
	end
	local ok, turn = pcall(function()
		return DataStoreService:GetDataStore(store):IncrementAsync(TURN_KEY, 1)
	end)
	if not ok then
		warn(`The turn was not read, so the first subject runs: {turn}`)
		return names[1]
	end
	return names[(turn - 1) % #names + 1]
end

-- A setting's value when it is text that is not empty.
local function textOf(value: unknown): string?
	return if type(value) == "string" and value ~= "" then value else nil
end

local function numberOf(value: unknown): number?
	return if type(value) == "number" then value else nil
end

-- Settings come from the arguments of a StudioTestService test, or from attributes on
-- Workspace when the place is played by hand. Without either, the place does nothing.
local function readSettings(): (Runner.Settings?, boolean)
	local ok, arguments = false, nil
	if StudioTestService then
		ok, arguments = pcall(StudioTestService.GetTestArgs, StudioTestService)
	end
	if ok and type(arguments) == "table" then
		local given = arguments :: { [string]: unknown }
		local subject = textOf(given.Subject)
		if subject then
			return {
				Subject = subject,
				Profile = textOf(given.Profile) or "Smoke",
				Clients = numberOf(given.Clients) or 1,
				Only = textOf(given.Only),
				ResultsUrl = textOf(given.ResultsUrl),
				Machine = textOf(given.Machine),
			},
				true
		end
	end

	local subject = textOf(Workspace:GetAttribute("BenchSubject"))
	if not subject then
		return nil, false
	end
	local store = textOf(Workspace:GetAttribute("BenchResultsStore"))
	return {
		Subject = subjectInTurn(subject, store),
		Profile = textOf(Workspace:GetAttribute("BenchProfile")) or "Smoke",
		Clients = numberOf(Workspace:GetAttribute("BenchClients")) or 1,
		Only = textOf(Workspace:GetAttribute("BenchOnly")),
		ResultsUrl = textOf(Workspace:GetAttribute("BenchResultsUrl")),
		ResultsStore = store,
		Machine = textOf(Workspace:GetAttribute("BenchMachine")),
	},
		false
end

local function setStatus(status: string)
	Workspace:SetAttribute(STATUS_ATTRIBUTE, status)
end

-- What a report measured and where: the build, the engine of each side and the machine.
local function provenance(settings: Runner.Settings, session: Session.Session): { [string]: any }
	local clientEngines: { string } = {}
	for _, player in session.Members do
		table.insert(clientEngines, session.EngineVersions[player])
	end
	return {
		Build = Build,
		Machine = settings.Machine,
		Studio = RunService:IsStudio(),
		ServerEngine = Control.EngineVersion(),
		ClientEngines = clientEngines,
	}
end

local function runProbesAsync(settings: Runner.Settings): { [string]: any }
	local session = Session.new(Control.NoSubject)
	setStatus("Waiting for clients")
	assert(Session.AwaitMembersAsync(session, 1, JOIN_TIMEOUT_SECONDS), "no client joined")
	task.wait(SETTLE_SECONDS)

	-- The probes count what arrives, so a second client would be counted as the first.
	assert(#session.Members == 1, "the probes need exactly one client")

	setStatus("Probing")
	local origin = provenance(settings, session)
	local player = session.Members[1]
	local report = Probes.RunServerAsync(player, function(request: Probes.Request)
		local replies = Session.RequestAsync(session, "Probe", PROBE_TIMEOUT_SECONDS, request)
		return replies[player]
	end)

	Session.Destroy(session)
	return {
		Subject = PROBES_NAME,
		FinishedAt = os.time(),
		Provenance = origin,
		Probes = report,
	}
end

local function runAsync(settings: Runner.Settings): { [string]: any }
	if settings.Subject == PROBES_NAME then
		return runProbesAsync(settings)
	end

	local module = script.Parent.Subjects:FindFirstChild(settings.Subject)
	assert(module and module:IsA("ModuleScript"), `unknown subject {settings.Subject}`)
	local subject = (require :: any)(module) :: Subject.Subject

	local endpoint = Endpoint.LoadAsync("Server", subject)
	local stop = Endpoint.Start(endpoint)
	local session = Session.new(subject.Name)

	setStatus("Waiting for clients")
	local joined = Session.AwaitMembersAsync(session, settings.Clients, JOIN_TIMEOUT_SECONDS)
	assert(joined, `only {#session.Members} of {settings.Clients} clients joined`)

	task.wait(SETTLE_SECONDS)
	-- The report is for this many clients, and each one adds to what the server does.
	assert(
		#session.Members == settings.Clients,
		`{#session.Members} clients are in a session for {settings.Clients}`
	)

	local clientLoadSeconds: { number } = {}
	for _, player in session.Members do
		table.insert(clientLoadSeconds, session.LoadSeconds[player])
	end
	local origin = provenance(settings, session)

	local runs = Runner.RunAsync(settings, session, endpoint, setStatus)

	stop()
	Session.Destroy(session)
	return {
		Subject = subject.Name,
		Profile = settings.Profile,
		Clients = settings.Clients,
		Only = settings.Only,
		FinishedAt = os.time(),
		Provenance = origin,
		Messages = Messages.ByName,
		ServerLoadSeconds = endpoint.LoadSeconds,
		ClientLoadSeconds = clientLoadSeconds,
		Runs = runs,
	}
end

local function traced(problem: unknown): string
	return debug.traceback(tostring(problem), 2)
end

local function main()
	local settings, fromTestService = readSettings()
	if settings == nil then
		return
	end

	setStatus("Starting")
	local ok, outcome = xpcall(runAsync, traced, settings)
	local report: { [string]: any } = if ok then outcome else { Error = tostring(outcome) }

	local json = HttpService:JSONEncode(report)
	if #json < STRING_VALUE_LIMIT then
		local results = Instance.new("StringValue")
		results.Name = RESULTS_NAME
		results.Value = json
		results.Parent = ServerStorage
	end
	setStatus(if ok then "Done" else "Failed")

	if settings.ResultsUrl then
		local posted, problem = pcall(HttpService.PostAsync, HttpService, settings.ResultsUrl, json)
		if not posted then
			warn(`Results were not posted: {problem}`)
		end
	end

	-- A live server has no other place to leave a report where it can be read afterwards.
	if settings.ResultsStore then
		local key = `{settings.Subject}-{settings.Clients}-{os.time()}`
		local stored, problem = pcall(function()
			DataStoreService:GetDataStore(settings.ResultsStore):SetAsync(key, json)
		end)
		if stored then
			print(`Results are in the data store {settings.ResultsStore} under {key}`)
		else
			warn(`Results were not stored: {problem}`)
		end
	end

	if fromTestService and StudioTestService then
		StudioTestService:EndTest(json)
	elseif not RunService:IsStudio() then
		-- The server closes once it is empty, and the next one takes the next subject.
		local outcomeText = if ok then "finished" else "failed"
		for _, player in Players:GetPlayers() do
			player:Kick(
				`The {settings.Subject} session {outcomeText}. Join again for the next one.`
			)
		end
	end
end

main()
