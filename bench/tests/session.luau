--!strict
-- Runs the harness's server script under Lune, with the engine and the modules it requires
-- replaced, to check that a session measures only with the clients it was asked for. Run it
-- with `lune run bench/tests/session.luau` from the repository root.

local fs = (require :: any)("@lune/fs")
local luau = (require :: any)("@lune/luau")
local serde = (require :: any)("@lune/serde")

local MAIN = "bench/src/server/Main.server.luau"

local function nothing() end

-- What the script reports from a session of `asked` clients that `joined` have joined, and
-- whether it went on to run the workloads.
local function run(asked: number, joined: number): (any, boolean)
	local reported: string? = nil
	local ran = false
	local members: { any } = {}
	for index = 1, joined do
		table.insert(members, { UserId = index })
	end
	local session = { Members = members, LoadSeconds = {}, EngineVersions = {} }

	local subject = {
		IsA = function()
			return true
		end,
	}
	local modules: { [any]: any } = {
		Build = {},
		Control = {
			NoSubject = "None",
			EngineVersion = function()
				return "1"
			end,
		},
		Endpoint = {
			LoadAsync = function()
				return { LoadSeconds = 0 }
			end,
			Start = function()
				return nothing
			end,
		},
		Messages = { ByName = {} },
		Probes = {},
		Subject = {},
		Runner = {
			RunAsync = function()
				ran = true
				return {}
			end,
		},
		Session = {
			new = function()
				return session
			end,
			AwaitMembersAsync = function(_session: any, count: number)
				return joined >= count
			end,
			Destroy = nothing,
		},
		TestService = {
			GetTestArgs = function()
				return { Subject = "Frit", Clients = asked }
			end,
			EndTest = function(_self: any, json: string)
				reported = json
			end,
		},
		[subject] = { Name = "Frit" },
	}
	local names = setmetatable({}, {
		__index = function(_names: any, name: string)
			return name
		end,
	})
	local services: { [string]: any } = {
		HttpService = {
			JSONEncode = function(_self: any, value: any)
				return serde.encode("json", value)
			end,
		},
		ReplicatedStorage = { Bench = names, Generated = names },
		RunService = {
			IsStudio = function()
				return true
			end,
		},
		Workspace = { SetAttribute = nothing },
	}
	local chunk = luau.load(fs.readFile(MAIN), {
		debugName = MAIN,
		environment = {
			game = {
				GetService = function(_self: any, name: string)
					return services[name] or {}
				end,
			},
			script = {
				Parent = {
					Runner = "Runner",
					Session = "Session",
					Subjects = {
						FindFirstChild = function()
							return subject
						end,
					},
				},
			},
			require = function(module: any)
				return modules[module]
			end,
			Instance = {
				new = function()
					return {}
				end,
			},
			task = { wait = nothing },
		},
	})
	chunk()
	assert(reported, "the session reported nothing")
	return serde.decode("json", reported), ran
end

for _, asked in { 1, 2, 8 } do
	local report, ran = run(asked, asked)
	assert(ran and report.Error == nil and report.Clients == asked, `{asked} of {asked} clients`)
	report, ran = run(asked, asked + 1)
	local expected = `{asked + 1} clients are in a session for {asked}`
	assert(not ran, `a session for {asked} clients ran with {asked + 1}`)
	assert(string.find(report.Error, expected, 1, true), `refused with: {report.Error}`)
end
print("pass: a session runs only with the clients it was asked for")
