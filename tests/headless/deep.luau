--!strict
-- Tables with many fields and an array nested nearly as deep as the compiler allows. Every
-- module compiles at each optimization level, and the two that Lune has the types for, a
-- union variant and what a request returns, arrive as they were sent. `tests/headless.sh`
-- builds the modules and runs it.

local fs = (require :: any)("@lune/fs")
local luau = (require :: any)("@lune/luau")

local function compileAll(path: string): number
	local count = 0
	for _, name in fs.readDir(path) do
		local entry = `{path}/{name}`
		if fs.isDir(entry) then
			count += compileAll(entry)
		else
			for level = 0, 2 do
				local ok, problem =
					pcall(luau.compile, fs.readFile(entry), { optimizationLevel = level })
				if not ok then
					error(`{entry} at -O{level}: {problem}`)
				end
			end
			count += 1
		end
	end
	return count
end

-- Before the modules are required, since Lune hangs on one that does not compile.
local modules = compileAll("net")

local Client = require("./net/client")
local Memory = require("./net/Memory")
local Server = require("./net/server")

local function filled(levels: number): { [string]: any }
	local deep: any = 7
	for _ = 1, levels do
		deep = { deep }
	end
	local value: { [string]: any } = { deep = deep, after = 255 }
	for index = 1, 126 do
		value[`a{index}`] = index
	end
	return value
end

local function same(actual: any, expected: any): boolean
	if type(actual) ~= "table" or type(expected) ~= "table" then
		return actual == expected
	end
	for key, value in expected do
		if not same(actual[key], value) then
			return false
		end
	end
	for key in actual do
		if expected[key] == nil then
			return false
		end
	end
	return true
end

local record = filled(30)
local choice = filled(29)
choice.kind = "Many"
local none = { kind = "None" }
local received: { any } = {}
Server.Deep.Chosen.On(function(_, value)
	table.insert(received, value)
end)
Server.Deep.Fetch.Handle(function()
	return record :: any
end)
Server.Start()
local started = Memory.Spawn(Client.StartAsync)
Memory.Settle()
assert(started[1], "StartAsync")

assert(Client.Deep.Chosen.Fire(choice :: any), "Fire")
assert(Client.Deep.Chosen.Fire(none :: any), "Fire")
local fetched = Memory.Spawn(Client.Deep.Fetch.CallAsync, 1)
Memory.Step(1)
Memory.Settle()
assert(same(received, { choice, none }), "what the server received")
assert(fetched[1].Ok and same(fetched[1].Value, record), "what the handler returned")
Server.Destroy()
Memory.Settle()
print(`pass: {modules} modules compile at -O0 to -O2, and the deepest values arrive whole`)
