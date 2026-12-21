--!strict
-- Times receiving wide and narrow messages on two builds of the same schema, Base and Head,
-- in one session, with one client. Every round runs every case on both builds, the first
-- build alternating between rounds, so that each round gives a paired comparison. Started
-- with `WideBench = true` in the test arguments; see `bench/README.md`.

local HttpService = game:GetService("HttpService")
local Players = game:GetService("Players")
local ReplicatedStorage = game:GetService("ReplicatedStorage")
local RunService = game:GetService("RunService")
local ServerScriptService = game:GetService("ServerScriptService")

local Handover = require(ReplicatedStorage.Bench.Handover)
local ReceiveTimer = require(ReplicatedStorage.Bench.ReceiveTimer)
local StudioTestService = require(ReplicatedStorage.Bench.TestService)
local Subject = require(ReplicatedStorage.Bench.Subject)
local Builds = require(ReplicatedStorage.WideBench.Builds)
local Cases = require(ReplicatedStorage.WideBench.Cases)
local Meter = require(ReplicatedStorage.WideBench.Meter)

type Settings = {
	Rounds: number,
	Frames: number,
	ResultsUrl: string?,
	Machine: string?,
}
-- One case on one build in one round. Times are nanoseconds a message.
type Row = {
	Round: number,
	Build: string,
	Case: string,
	Median: number,
	Mean: number,
	Samples: number,
	Delivered: number,
	Expected: number,
}
type Summary = {
	Case: string,
	Base: number,
	Head: number,
	-- Head against Base in each round, as a fraction.
	Change: number,
	ChangeLow: number,
	ChangeHigh: number,
}

local REPLY_SECONDS = 30

local replies: { [string]: { { any } } } = {}

local function median(values: { number }): number
	if #values == 0 then
		return 0 / 0
	end
	local sorted = table.clone(values)
	table.sort(sorted)
	local middle = #sorted // 2
	if #sorted % 2 == 1 then
		return sorted[middle + 1]
	end
	return (sorted[middle] + sorted[middle + 1]) / 2
end

local function mean(values: { number }): number
	local total = 0
	for _, value in values do
		total += value
	end
	return total / #values
end

local function settingsOf(): Settings?
	if not StudioTestService then
		return nil
	end
	local ok, arguments = pcall(StudioTestService.GetTestArgs, StudioTestService)
	if not ok or type(arguments) ~= "table" or arguments.WideBench ~= true then
		return nil
	end
	return {
		Rounds = tonumber(arguments.Rounds) or 5,
		Frames = tonumber(arguments.Frames) or 60,
		ResultsUrl = if type(arguments.ResultsUrl) == "string" then arguments.ResultsUrl else nil,
		Machine = if type(arguments.Machine) == "string" then arguments.Machine else nil,
	}
end

-- Waits for the client's next reply of a kind and returns what came with it.
local function replyAsync(kind: string): { any }
	local deadline = os.clock() + REPLY_SECONDS
	while true do
		local queue = replies[kind]
		if queue and #queue > 0 then
			return table.remove(queue, 1) :: { any }
		end
		assert(os.clock() < deadline, `the client did not reply {kind}`)
		RunService.Heartbeat:Wait()
	end
end

local function loadBuild(name: string, order: ReceiveTimer.Order): Meter.Meter
	-- The build creates its own remotes; its link is given these, already connected.
	local reliable = Instance.new("RemoteEvent")
	local unreliable = Instance.new("UnreliableRemoteEvent")
	Handover.Offer(reliable)
	Handover.Offer(unreliable)
	local remotes: { Subject.Remote } = {
		{ Instance = reliable, Reliable = true },
		{ Instance = unreliable, Reliable = false },
	}
	local events: { string } = {}
	for _, case in Cases.List do
		if case.Direction == "Up" and not table.find(events, case.Event) then
			table.insert(events, case.Event)
		end
	end
	return Meter.new(name, "Server", order, remotes, function()
		local module = ServerScriptService.WideBench:FindFirstChild(name)
		assert(module, `there is no {name} build`)
		local network: any = (require :: any)(module)
		network.Start()
		return network
	end, events)
end

-- Sends `frames` frames of a case to the player, one a frame.
local function sendAsync(meter: Meter.Meter, case: Cases.Case, player: Player, frames: number)
	local fire = meter.Network.Wide[case.Event].Fire
	for _ = 1, frames do
		for _ = 1, case.Messages do
			assert(fire(player, table.unpack(Cases.Values, 1, case.Width)), "a message was refused")
		end
		meter.Network.Flush()
		RunService.Heartbeat:Wait()
	end
end

-- Runs a case on one build and returns its samples and how many messages arrived.
local function runAsync(
	control: RemoteEvent,
	player: Player,
	meter: Meter.Meter,
	caseIndex: number,
	frames: number
): ({ number }, number)
	local case = Cases.List[caseIndex]
	local count = frames * case.Messages
	if case.Direction == "Up" then
		return Meter.MeasureAsync(meter, count, function()
			control:FireClient(player, "Send", meter.Name, caseIndex, frames)
			replyAsync("Sent")
		end)
	end
	control:FireClient(player, "Expect", meter.Name, caseIndex, count)
	replyAsync("Expecting")
	sendAsync(meter, case, player, frames)
	local reply = replyAsync("Samples")
	return reply[1] :: { number }, reply[2] :: number
end

local function summarize(rows: { Row }): { Summary }
	local byCase: { [string]: { [string]: { [number]: number } } } = {}
	for _, row in rows do
		local case = byCase[row.Case] or {}
		byCase[row.Case] = case
		local build = case[row.Build] or {}
		case[row.Build] = build
		build[row.Round] = row.Median
	end
	local summaries: { Summary } = {}
	for _, case in Cases.List do
		local builds = byCase[case.Name]
		local base: { number } = {}
		local head: { number } = {}
		local changes: { number } = {}
		for round, time in builds.Base do
			table.insert(base, time)
			table.insert(head, builds.Head[round])
			table.insert(changes, builds.Head[round] / time - 1)
		end
		table.sort(changes)
		table.insert(summaries, {
			Case = case.Name,
			Base = median(base),
			Head = median(head),
			Change = median(changes),
			ChangeLow = changes[1],
			ChangeHigh = changes[#changes],
		})
	end
	return summaries
end

local function main()
	local settings = settingsOf()
	if not settings then
		return
	end

	local control = Instance.new("RemoteEvent")
	control.Name = Cases.ControlName
	control.OnServerEvent:Connect(function(_player: Player, kind: string, ...: any)
		local queue = replies[kind] or {}
		replies[kind] = queue
		table.insert(queue, { ... })
	end)
	control.Parent = ReplicatedStorage

	local order: ReceiveTimer.Order = ReceiveTimer.DetectOrderAsync()
	local meters: { [string]: Meter.Meter } = {}
	local list: { Meter.Meter } = {}
	for _, name in Cases.Builds do
		meters[name] = loadBuild(name, order)
		table.insert(list, meters[name])
	end
	Meter.SampleEachFrame(list)

	replyAsync("Ready")
	local player = Players:GetPlayers()[1]

	local rows: { Row } = {}
	local problems: { string } = {}
	for round = 1, settings.Rounds do
		local first = if round % 2 == 1 then 1 else 2
		for caseIndex, case in Cases.List do
			for step = 0, 1 do
				local meter = meters[Cases.Builds[(first + step - 1) % 2 + 1]]
				runAsync(control, player, meter, caseIndex, Cases.WarmupFrames)
				local samples, delivered =
					runAsync(control, player, meter, caseIndex, settings.Frames)
				local expected = settings.Frames * case.Messages
				if delivered < expected then
					table.insert(problems, `{case.Name} on {meter.Name}: {delivered} of {expected}`)
				end
				table.insert(rows, {
					Round = round,
					Build = meter.Name,
					Case = case.Name,
					Median = median(samples) * 1e9,
					Mean = mean(samples) * 1e9,
					Samples = #samples,
					Delivered = delivered,
					Expected = expected,
				})
			end
		end
	end

	local summaries = summarize(rows)
	local lines = { `Base: {Builds.Base}`, `Head: {Builds.Head}` }
	for _, summary in summaries do
		table.insert(
			lines,
			string.format(
				"%-22s %7.0f %7.0f ns  %+6.1f%% (rounds %+.1f to %+.1f)",
				summary.Case,
				summary.Base,
				summary.Head,
				summary.Change * 100,
				summary.ChangeLow * 100,
				summary.ChangeHigh * 100
			)
		)
	end
	print(table.concat(lines, "\n"))

	local report = {
		Kind = "WideBench",
		Builds = Builds,
		Machine = settings.Machine,
		Rounds = settings.Rounds,
		Frames = settings.Frames,
		Unmatched = { Base = meters.Base.Timer.Unmatched, Head = meters.Head.Timer.Unmatched },
		Problems = problems,
		Rows = rows,
		Summary = summaries,
		FinishedAt = DateTime.now():ToIsoDate(),
	}
	local json = HttpService:JSONEncode(report)
	if settings.ResultsUrl then
		local posted, problem = pcall(HttpService.PostAsync, HttpService, settings.ResultsUrl, json)
		if not posted then
			warn(`the report was not posted: {problem}`)
		end
	end
	if StudioTestService then
		StudioTestService:EndTest(json)
	end
end

main()
