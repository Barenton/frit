--!strict

export type Side = "Server" | "Client"
export type MessageName =
	"SmallCommand"
	| "Movement"
	| "Input"
	| "Inventory"
	| "ChatToServer"
	| "ChatToClient"
export type Message = {
	Name: MessageName,
	From: Side,
	Reliable: boolean,
}
export type Item = { id: number, amount: number, slot: number }
export type Builder = (index: number) -> ...any

local POOL_SIZE = 256
local CHAT_LENGTH = 64
local MAX_ITEMS = 128
local SEED = 20261213

local ORDER: { MessageName } = {
	"SmallCommand",
	"Movement",
	"Input",
	"Inventory",
	"ChatToServer",
	"ChatToClient",
}

local BY_NAME: { [string]: Message } = {
	SmallCommand = { Name = "SmallCommand", From = "Client", Reliable = true },
	Movement = { Name = "Movement", From = "Server", Reliable = false },
	Input = { Name = "Input", From = "Client", Reliable = false },
	Inventory = { Name = "Inventory", From = "Server", Reliable = true },
	ChatToServer = { Name = "ChatToServer", From = "Client", Reliable = true },
	ChatToClient = { Name = "ChatToClient", From = "Server", Reliable = true },
}

-- Every subject sends the same values, so the pools are filled once from a fixed seed.
local random = Random.new(SEED)
local positions = table.create(POOL_SIZE) :: { Vector3 }
local yaws = table.create(POOL_SIZE) :: { number }
local throttles = table.create(POOL_SIZE) :: { number }
local steers = table.create(POOL_SIZE) :: { number }
for slot = 1, POOL_SIZE do
	positions[slot] = Vector3.new(
		random:NextNumber(-2048, 2048),
		random:NextNumber(0, 256),
		random:NextNumber(-2048, 2048)
	)
	yaws[slot] = random:NextNumber(-math.pi, math.pi)
	throttles[slot] = random:NextNumber(-1, 1)
	steers[slot] = random:NextNumber(-1, 1)
end

local allItems = table.create(MAX_ITEMS) :: { Item }
for slot = 1, MAX_ITEMS do
	allItems[slot] = {
		id = random:NextInteger(0, 4294967295),
		amount = random:NextInteger(1, 999),
		slot = slot - 1,
	}
end

local chatBytes = table.create(CHAT_LENGTH) :: { number }
for index = 1, CHAT_LENGTH do
	chatBytes[index] = random:NextInteger(97, 122)
end
local chatText = string.char(table.unpack(chatBytes))

local inventories: { [number]: { Item } } = {}

local function inventoryOf(count: number): { Item }
	local items = inventories[count]
	if items == nil then
		assert(count >= 0 and count <= MAX_ITEMS, "inventory size out of range")
		items = table.move(allItems, 1, count, 1, table.create(count) :: { Item })
		inventories[count] = items
	end
	return items
end

local function builder(name: MessageName, variant: number?): Builder
	if name == "SmallCommand" then
		return function(index: number)
			return index % 4294967296
		end
	elseif name == "Movement" then
		local entities = variant or 50
		return function(index: number)
			local slot = index % POOL_SIZE + 1
			return index % entities, positions[slot], yaws[slot]
		end
	elseif name == "Input" then
		return function(index: number)
			local slot = index % POOL_SIZE + 1
			return throttles[slot], steers[slot], index % 256
		end
	elseif name == "Inventory" then
		local items = inventoryOf(variant or 16)
		return function()
			return items
		end
	end
	return function()
		return chatText
	end
end

-- One number per delivered message, summed by the receiver. Two subjects that delivered the same
-- messages report the same sum.
local DIGEST: { [string]: (a: any, b: any, c: any) -> number } = {
	SmallCommand = function(id: number)
		return id
	end,
	Movement = function(entity: number)
		return entity
	end,
	Input = function(_throttle: number, _steer: number, buttons: number)
		return buttons
	end,
	Inventory = function(items: { Item })
		return #items
	end,
	ChatToServer = function(text: string)
		return #text
	end,
	ChatToClient = function(text: string)
		return #text
	end,
}

return table.freeze({
	Order = table.freeze(ORDER),
	ByName = table.freeze(BY_NAME),
	Digest = table.freeze(DIGEST),
	Builder = builder,
})
