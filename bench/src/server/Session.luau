--!strict

local Players = game:GetService("Players")
local ReplicatedStorage = game:GetService("ReplicatedStorage")

local Control = require(ReplicatedStorage.Bench.Control)

-- The server's view of the clients taking part: who has loaded the subject, and what each has
-- answered to the requests still open.

export type Session = {
	Remote: RemoteEvent,
	SubjectName: string,
	-- Clients that have loaded the subject, in the order they did.
	Members: { Player },
	LoadSeconds: { [Player]: number },
	-- What `version()` returned on each member.
	EngineVersions: { [Player]: string },
	NextRequest: number,
	-- Answers so far to each open request, by request identity.
	Pending: { [number]: { [Player]: any } },
	-- Called when a client becomes a member, so a run in progress can bring it up to date.
	OnMember: ((player: Player) -> ())?,
	-- Called when a member leaves.
	OnLeft: ((player: Player) -> ())?,
	Connections: { RBXScriptConnection },
}

-- Sends a message that expects no answer.
local function send(session: Session, player: Player, kind: Control.Kind, payload: any)
	session.Remote:FireClient(player, kind, Control.NoRequest, payload)
end

local function broadcast(session: Session, kind: Control.Kind, payload: any)
	for _, player in session.Members do
		session.Remote:FireClient(player, kind, Control.NoRequest, payload)
	end
end

local function new(subjectName: string): Session
	local session: Session = {
		Remote = Control.Create(),
		SubjectName = subjectName,
		Members = {},
		LoadSeconds = {},
		EngineVersions = {},
		NextRequest = 1,
		Pending = {},
		OnMember = nil,
		OnLeft = nil,
		Connections = {},
	}

	local function onMessage(player: Player, kind: Control.Kind, request: number, payload: any)
		if kind == "Hello" then
			send(session, player, "Load", subjectName)
		elseif kind == "Loaded" then
			if table.find(session.Members, player) == nil then
				local loaded = payload :: Control.Loaded
				session.LoadSeconds[player] = loaded.LoadSeconds
				session.EngineVersions[player] = loaded.EngineVersion
				table.insert(session.Members, player)
				if session.OnMember then
					session.OnMember(player)
				end
			end
		elseif kind == "Reply" then
			local replies = session.Pending[request]
			if replies then
				replies[player] = payload
			end
		end
	end

	local function onPlayerRemoving(player: Player)
		local index = table.find(session.Members, player)
		if index then
			table.remove(session.Members, index)
			if session.OnLeft then
				session.OnLeft(player)
			end
		end
	end

	table.insert(session.Connections, session.Remote.OnServerEvent:Connect(onMessage))
	table.insert(session.Connections, Players.PlayerRemoving:Connect(onPlayerRemoving))
	return session
end

local function awaitMembersAsync(session: Session, count: number, timeoutSeconds: number): boolean
	local deadline = os.clock() + timeoutSeconds
	while #session.Members < count do
		if os.clock() > deadline then
			return false
		end
		task.wait()
	end
	return true
end

-- Sends a request to the clients that are members now and waits for each to answer. Returns the
-- answers and how many of those clients are still members and did not answer in time. A client
-- that leaves is no longer waited for, and one that joins later was never asked.
local function requestAsync(
	session: Session,
	kind: Control.Kind,
	timeoutSeconds: number,
	payload: any
): ({ [Player]: any }, number)
	local request = session.NextRequest
	session.NextRequest += 1

	local recipients = table.clone(session.Members)
	local replies: { [Player]: any } = {}
	session.Pending[request] = replies
	for _, player in recipients do
		session.Remote:FireClient(player, kind, request, payload)
	end

	local deadline = os.clock() + timeoutSeconds
	local missing = 0
	repeat
		missing = 0
		for _, player in recipients do
			if replies[player] == nil and table.find(session.Members, player) then
				missing += 1
			end
		end
		if missing > 0 then
			task.wait()
		end
	until missing == 0 or os.clock() > deadline

	session.Pending[request] = nil
	return replies, missing
end

local function destroy(session: Session)
	for _, connection in session.Connections do
		connection:Disconnect()
	end
	table.clear(session.Connections)
	session.Remote:Destroy()
end

return table.freeze({
	new = new,
	Send = send,
	Broadcast = broadcast,
	AwaitMembersAsync = awaitMembersAsync,
	RequestAsync = requestAsync,
	Destroy = destroy,
})
