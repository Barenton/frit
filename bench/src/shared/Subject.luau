--!strict

local ReplicatedStorage = game:GetService("ReplicatedStorage")

local Handover = require(script.Parent.Handover)
local Messages = require(script.Parent.Messages)

export type RemoteSpec = {
	-- Folder under ReplicatedStorage, or nil when the remote sits directly in it.
	Folder: string?,
	Name: string,
	Reliable: boolean,
}
export type Remote = {
	-- A RemoteEvent when Reliable, otherwise an UnreliableRemoteEvent.
	Instance: Instance,
	Reliable: boolean,
}
-- What a subject exposes once its generated module has been required. Server fire functions
-- take the player first. Server listeners receive the player first.
export type Loaded = {
	-- Starts a subject that does not start when it is required. It may yield.
	StartAsync: (() -> ())?,
	Flush: () -> (),
	Fire: { [string]: (...any) -> () },
	FireAll: { [string]: (...any) -> () },
	On: { [string]: (listener: (...any) -> ()) -> () },
}
export type Subject = {
	Name: string,
	-- The remotes the subject sends buffers through. The harness connects to them before and
	-- after the subject does, to time the subject's own handler. Empty for raw remotes.
	Remotes: { RemoteSpec },
	-- The subject creates its remotes itself on the server and does not start if they
	-- exist. The harness then makes them without a parent and hands them over.
	OwnsRemotes: boolean?,
	Load: () -> Loaded,
}

local WAIT_SECONDS = 30

local function noop() end

-- Zap, Blink and BlinkBlox all generate one table per event with Fire, FireAll and On, so one
-- function maps any of their modules onto the harness's contract. The harness calls the
-- generated functions directly, with nothing in between.
local function adapt(generated: any, flush: () -> (), side: Messages.Side): Loaded
	local loaded: Loaded = { Flush = flush, Fire = {}, FireAll = {}, On = {} }
	for _, name in Messages.Order do
		local event = generated[name]
		if Messages.ByName[name].From ~= side then
			loaded.On[name] = event.On
		else
			loaded.Fire[name] = event.Fire
			loaded.FireAll[name] = event.FireAll or noop
		end
	end
	return loaded
end

-- All three compilers reuse a remote that already exists under the expected name, which is what
-- lets the server connect to it before they do.
local function createRemotes(specs: { RemoteSpec }): { Remote }
	local remotes = table.create(#specs) :: { Remote }
	for index, spec in specs do
		local parent: Instance = ReplicatedStorage
		if spec.Folder then
			local folder = ReplicatedStorage:FindFirstChild(spec.Folder)
			if folder then
				parent = folder
			else
				local created = Instance.new("Folder")
				created.Name = spec.Folder
				created.Parent = ReplicatedStorage
				parent = created
			end
		end

		local instance: Instance = if spec.Reliable
			then Instance.new("RemoteEvent")
			else Instance.new("UnreliableRemoteEvent")
		instance.Name = spec.Name
		instance.Parent = parent
		remotes[index] = { Instance = instance, Reliable = spec.Reliable }
	end
	return remotes
end

-- Makes the remotes without naming or parenting them, and offers them to the subject, which
-- takes them when it creates its own.
local function createOwnedRemotes(specs: { RemoteSpec }): { Remote }
	local remotes = table.create(#specs) :: { Remote }
	for index, spec in specs do
		local instance: Instance = if spec.Reliable
			then Instance.new("RemoteEvent")
			else Instance.new("UnreliableRemoteEvent")
		remotes[index] = { Instance = instance, Reliable = spec.Reliable }
		Handover.Offer(instance)
	end
	return remotes
end

local function waitForRemotesAsync(specs: { RemoteSpec }): { Remote }
	local remotes = table.create(#specs) :: { Remote }
	for index, spec in specs do
		local parent: Instance = ReplicatedStorage
		if spec.Folder then
			parent = ReplicatedStorage:WaitForChild(spec.Folder, WAIT_SECONDS) :: Instance
			assert(parent, `folder {spec.Folder} did not replicate`)
		end

		local instance = parent:WaitForChild(spec.Name, WAIT_SECONDS)
		assert(instance, `remote {spec.Name} did not replicate`)
		remotes[index] = { Instance = instance, Reliable = spec.Reliable }
	end
	return remotes
end

return table.freeze({
	Adapt = adapt,
	CreateRemotes = createRemotes,
	CreateOwnedRemotes = createOwnedRemotes,
	WaitForRemotesAsync = waitForRemotesAsync,
})
