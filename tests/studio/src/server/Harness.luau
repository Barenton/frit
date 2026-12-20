--!strict
-- Runs named cases, keeps their results and talks to the test clients.

export type Result = {
	Name: string,
	Passed: boolean,
	Message: string?,
}

-- Calls a step on a test client and returns what the step returned.
export type Client = (step: string, ...any) -> ...any

-- What the cases that need players are given. `Other` is a second client, when the test
-- was started with two.
export type Context = {
	Main: Client,
	MainPlayer: Player,
	Other: Client?,
	OtherPlayer: Player?,
	-- Every line the server has logged since the run began.
	Logs: { string },
	-- Brings in one more test client and waits for it. Only a run StudioTestService started
	-- can add clients.
	Join: (() -> (Client, Player))?,
}

local DEFAULT_WAIT_SECONDS = 5

local results: { Result } = {}

local function traceback(problem: unknown): string
	return debug.traceback(tostring(problem), 2)
end

local function case(name: string, body: () -> ())
	local ok, problem = xpcall(body :: any, traceback)
	table.insert(results, {
		Name = name,
		Passed = ok,
		Message = if ok then nil else tostring(problem),
	})
	if ok then
		print(`[FritTest] pass: {name}`)
	else
		warn(`[FritTest] FAIL: {name}\n{problem}`)
	end
end

local function waitFor(what: string, predicate: () -> boolean, timeoutSeconds: number?)
	local deadline = os.clock() + (timeoutSeconds or DEFAULT_WAIT_SECONDS)
	while not predicate() do
		if os.clock() > deadline then
			error(`timed out waiting for {what}`, 0)
		end
		task.wait()
	end
end

local function newClient(control: RemoteFunction, player: Player): Client
	return function(step: string, ...: any): ...any
		local answer = table.pack(control:InvokeClient(player, step, ...))
		if not answer[1] then
			error(`client step {step} failed: {answer[2]}`, 0)
		end
		return table.unpack(answer, 2, answer.n)
	end
end

-- Adds up the summaries of the network with this scope: each is a header line and then
-- `key: count` lines.
local function reportTotals(logs: { string }, scope: string): { [string]: number }
	local totals: { [string]: number } = {}
	for _, message in logs do
		if not string.find(message, `[{scope}] since the last report`, 1, true) then
			continue
		end
		for key, count in string.gmatch(message, "\n%s+([^\n]-): (%d+)") do
			totals[key] = (totals[key] or 0) + (tonumber(count) :: number)
		end
	end
	return totals
end

local function getResults(): { Result }
	return table.clone(results)
end

return table.freeze({
	Case = case,
	WaitFor = waitFor,
	NewClient = newClient,
	ReportTotals = reportTotals,
	Results = getResults,
})
