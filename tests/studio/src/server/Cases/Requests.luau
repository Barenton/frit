--!strict
-- Requests on the edge fixture's network: what a handler returns, each way a call can
-- fail, and the bounds on calls that are waiting.

local ReplicatedStorage = game:GetService("ReplicatedStorage")
local RunService = game:GetService("RunService")
local ServerScriptService = game:GetService("ServerScriptService")

local Check = require(ReplicatedStorage.Tests.Check)
local Harness = require(script.Parent.Parent.Harness)
local Network = require(ServerScriptService.EdgeServer.network)

local Calls = Network.Calls

local IN_FLIGHT_PER_PLAYER = 64
-- `pending` in the fixture's `frit.toml`.
local PENDING_CALLS = 80

local function failed(result: any, reason: string, what: string)
	Check.Equal(result.Ok, false, what)
	Check.Equal(result.Error, reason, `{what}, its error`)
end

-- How many of the results failed for each reason, with "Ok" for those that did not.
local function tally(results: { any }): { [string]: number }
	local counts: { [string]: number } = {}
	for _, result in results do
		local key = if result.Ok then "Ok" else result.Error
		counts[key] = (counts[key] or 0) + 1
	end
	return counts
end

local function noHandler(context: Harness.Context)
	failed(context.Main("call", "Edge.Calls.Ping"), "NoHandler", "a call nothing handles")
end

local function values(context: Harness.Context)
	local caller: Player? = nil
	local removers: { () -> () } = {
		Calls.Tuned.Handle(function()
			return { tone = "High" } :: any
		end),
		Calls.Empty.Handle(function()
			return {}
		end),
		Calls.Add.Handle(function(player: Player, a: number, b: number): number
			caller = player
			return a + b
		end),
		Calls.Ping.Handle(function() end),
		Calls.Split.Handle(function(_player: Player, text: string)
			local tail = string.sub(text, 2)
			return { head = string.sub(text, 1, 1), tail = if tail == "" then nil else tail }
		end),
		Calls.Find.Handle(function(_player: Player, id: number)
			return if id == 0 then nil else { total = -id, count = 3 }
		end),
		Calls.Many.Handle(function(_player: Player, call: number, a: number, b: number, c: number)
			return { call, a, b, c }
		end),
	}

	local sum = context.Main("call", "Edge.Calls.Add", 300, -20)
	Check.Same(sum, { Ok = true, Value = 280 }, "Add")
	Check.Equal(caller, context.MainPlayer, "the player the handler was given")
	Check.Same(context.Main("call", "Edge.Calls.Ping"), { Ok = true }, "Ping")
	Check.Same(
		context.Main("call", "Edge.Calls.Split", "abc"),
		{ Ok = true, Value = { head = "a", tail = "bc" } },
		"Split"
	)
	Check.Same(
		context.Main("call", "Edge.Calls.Split", "a"),
		{ Ok = true, Value = { head = "a" } },
		"Split with nothing after the head"
	)
	Check.Same(
		context.Main("call", "Edge.Calls.Find", 7),
		{ Ok = true, Value = { total = -7, count = 3 } },
		"Find"
	)
	Check.Same(context.Main("call", "Edge.Calls.Find", 0), { Ok = true }, "Find without a value")
	Check.Same(
		context.Main("call", "Edge.Calls.Many", 1, 2, 3, 4),
		{ Ok = true, Value = { 1, 2, 3, 4 } },
		"Many"
	)

	Check.Same(
		context.Main("call", "Edge.Calls.Tuned"),
		{ Ok = true, Value = { tone = "High" } },
		"Tuned"
	)
	Check.Same(context.Main("call", "Edge.Calls.Empty"), { Ok = true, Value = {} }, "Empty")

	-- Calls made together are answered each with its own value.
	local together = context.Main("callEach", "Edge.Calls.Add", 20)
	for index, result in together do
		Check.Same(result, { Ok = true, Value = index * 2 }, `call {index} of 20`)
	end

	local problem = context.Main("callThrows", "Edge.Calls.Add", "text", 1)
	Check.Equal(string.find(problem, "Calls.Add a", 1, true) ~= nil, true, `the error ({problem})`)
	Check.Same(
		context.Main("call", "Edge.Calls.Add", 1, 1),
		{ Ok = true, Value = 2 },
		"Add after a refused argument"
	)
	for _, remove in removers do
		remove()
	end
end

local function handlerFails(context: Harness.Context)
	local remove = Calls.Add.Handle(function(): number
		error("the handler's own error")
	end)
	failed(context.Main("call", "Edge.Calls.Add", 1, 2), "HandlerError", "a handler that throws")
	remove()
	local logged = false
	for _, message in context.Logs do
		if
			string.find(message, "The handler for Calls.Add failed", 1, true)
			and string.find(message, "the handler's own error", 1, true)
		then
			logged = true
		end
	end
	Check.Equal(logged, true, "whether the server logged the error")

	remove = Calls.Add.Handle((function()
		return "text"
	end) :: any)
	failed(
		context.Main("call", "Edge.Calls.Add", 1, 2),
		"HandlerError",
		"a handler that returns another type"
	)
	remove()
end

local function oneHandler(context: Harness.Context)
	local first = Calls.Ping.Handle(function() end)
	Check.Throws("Calls.Ping already has a handler", Calls.Ping.Handle, function() end)
	first()
	first()
	failed(context.Main("call", "Edge.Calls.Ping"), "NoHandler", "a call after its handler left")
	local second = Calls.Ping.Handle(function() end)
	Check.Same(context.Main("call", "Edge.Calls.Ping"), { Ok = true }, "Ping with a new handler")
	second()
end

local function yields(context: Harness.Context)
	local removeWait = Calls.Wait.Handle(function(_player: Player, seconds: number): number
		task.wait(seconds)
		return 7
	end)
	local removeAdd = Calls.Add.Handle(function(_player: Player, a: number, b: number): number
		return a + b
	end)
	Check.Same(
		context.Main("call", "Edge.Calls.Wait", 0.1),
		{ Ok = true, Value = 7 },
		"a handler that yields"
	)
	-- The request allows half a second.
	failed(context.Main("call", "Edge.Calls.Wait", 1), "Timeout", "a handler that takes too long")
	-- Its reply comes after the caller has gone on, and is dropped.
	task.wait(1)
	Check.Same(
		context.Main("call", "Edge.Calls.Add", 2, 3),
		{ Ok = true, Value = 5 },
		"Add after a late reply"
	)
	Check.Equal(context.Main("state", "Edge"), "Ready", "the client's state")
	removeWait()
	removeAdd()
end

local function rate(context: Harness.Context)
	local remove = Calls.Slow.Handle(function(): boolean
		return true
	end)
	local counts = tally(context.Main("callMany", "Edge.Calls.Slow", 5))
	Check.Equal(counts.Ok, 2, "calls within a rate of 2 a second")
	Check.Equal(counts.RateLimited, 3, "calls over it")
	remove()
end

local function bounds(context: Harness.Context)
	local started = 0
	local release = false
	local remove = Calls.Add.Handle(function(_player: Player, a: number, b: number): number
		started += 1
		while not release do
			task.wait()
		end
		return a + b
	end)
	local sent = PENDING_CALLS + 1
	context.Main("callBegin", "Edge.Calls.Add", sent, 1, 2)
	Harness.WaitFor("as many handlers as one player may have running", function()
		return started >= IN_FLIGHT_PER_PLAYER
	end)
	task.wait(0.3)
	Check.Equal(started, IN_FLIGHT_PER_PLAYER, "handlers started for one player")
	release = true
	local results: { any }? = nil
	Harness.WaitFor("every call to end", function()
		results = context.Main("callEnd")
		return results ~= nil
	end)
	local counts = tally(results :: { any })
	Check.Equal(counts.Ok, IN_FLIGHT_PER_PLAYER, "calls that were handled")
	Check.Equal(
		counts.Overloaded,
		PENDING_CALLS - IN_FLIGHT_PER_PLAYER,
		"calls the server had no room for"
	)
	Check.Equal(counts.TooManyPending, 1, "calls over the client's limit")
	remove()
end

return function(context: Harness.Context)
	local function case(name: string, body: (Harness.Context) -> ())
		Harness.Case(name, function()
			body(context)
		end)
	end
	-- The network flushes by hand, and a reply waits for a flush as any message does.
	local flushing = RunService.Heartbeat:Connect(Network.Flush)
	case("a request without a handler says so", noHandler)
	case("a request returns what its handler returned", values)
	case("a handler that fails is reported to the caller", handlerFails)
	case("a request has one handler at a time", oneHandler)
	case("a handler can yield, and a call gives up at its timeout", yields)
	case("a request over its rate is answered, not run", rate)
	case("handlers and waiting calls are bounded", bounds)
	flushing:Disconnect()
end
