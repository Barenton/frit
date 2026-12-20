--!strict
--!nolint DeprecatedApi

local ReplicatedStorage = game:GetService("ReplicatedStorage")

-- The harness's own channel. It only carries traffic between measurements.
--
-- Every message is a kind, a request identity and a payload. Prepare, Corpus, Measure, Collect
-- and Probe are requests: the client answers each with a Reply that carries the same identity,
-- so that a late answer cannot be taken for the answer to a later request.

-- Senders stop at Settle so that what they sent can arrive, and receivers start counting at
-- Armed, before anyone sends the measured traffic.
export type Phase = "Idle" | "Warmup" | "Settle" | "Armed" | "Measure" | "Drain"
-- Server to client: Load, Prepare, Corpus, Phase, Measure, Collect, Leave, Probe.
-- Client to server: Hello, Loaded, Reply.
export type Kind =
	"Hello"
	| "Load"
	| "Loaded"
	| "Prepare"
	| "Corpus"
	| "Phase"
	| "Measure"
	| "Collect"
	| "Leave"
	| "Probe"
	| "Reply"
-- What a client sends with Loaded.
export type Loaded = { LoadSeconds: number, EngineVersion: string }

local NAME = "BenchControl"
-- Sent with Load when the run has no subject for the client to load.
local NO_SUBJECT = "None"
-- The identity of a message that expects no answer.
local NO_REQUEST = 0
local WAIT_SECONDS = 30
-- The engine version a report gives when the engine does not say.
local UNKNOWN_VERSION = "unknown"

local function create(): RemoteEvent
	local remote = Instance.new("RemoteEvent")
	remote.Name = NAME
	remote.Parent = ReplicatedStorage
	return remote
end

-- `version` is deprecated without a replacement, and nothing else gives a script the engine's
-- version. Selene's Roblox library does not define it. If the engine drops it, reports give the
-- version as unknown.
local function engineVersion(): string
	-- selene: allow(undefined_variable)
	local read = version
	if typeof(read) ~= "function" then
		return UNKNOWN_VERSION
	end
	return read()
end

local function loaded(loadSeconds: number): Loaded
	return { LoadSeconds = loadSeconds, EngineVersion = engineVersion() }
end

local function waitAsync(): RemoteEvent?
	return ReplicatedStorage:WaitForChild(NAME, WAIT_SECONDS) :: RemoteEvent?
end

return table.freeze({
	NoSubject = NO_SUBJECT,
	NoRequest = NO_REQUEST,
	Create = create,
	EngineVersion = engineVersion,
	Loaded = loaded,
	WaitAsync = waitAsync,
})
