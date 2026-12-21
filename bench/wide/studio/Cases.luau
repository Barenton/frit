--!strict
-- What the Studio wide-message benchmark runs, shared by its server and client.

export type Direction = "Up" | "Down"
export type Case = {
	Name: string,
	-- The event's name in the `Wide` namespace.
	Event: string,
	Direction: Direction,
	Width: number,
	-- Messages sent in each frame, which share a packet.
	Messages: number,
}

local CASES: { Case } = {}

local function add(direction: Direction, kind: string, width: number, messages: number)
	table.insert(CASES, {
		Name = `{direction} {kind} {messages}x{width}`,
		Event = `{direction}{kind}{width}`,
		Direction = direction,
		Width = width,
		Messages = messages,
	})
end

-- Messages of up to three arguments take the path that did not change, so they are the
-- controls. A packet of one message shows what each packet costs.
local function addDirection(direction: Direction)
	add(direction, "Reliable", 1, 1)
	add(direction, "Reliable", 8, 1)
	for _, kind in { "Reliable", "Batched" } do
		for _, width in { 1, 3, 4, 8, 16 } do
			add(direction, kind, width, 32)
		end
	end
end
addDirection("Up")
addDirection("Down")

local values: { number } = table.create(16, 0)
for index = 1, 16 do
	values[index] = index * 7
end

return table.freeze({
	List = table.freeze(CASES),
	Builds = table.freeze({ "Base", "Head" }),
	-- The arguments every message is sent with, as many as it takes.
	Values = table.freeze(values),
	WarmupFrames = 10,
	ControlName = "WideBenchControl",
	-- How long a side waits for the messages of a case before it gives up on the rest.
	ArrivalSeconds = 3,
})
