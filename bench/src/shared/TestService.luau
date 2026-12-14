--!strict
-- Studio's test service. A live server and its clients do not have it.

local found, service = pcall(function(): StudioTestService
	return game:GetService("StudioTestService")
end)

return if found then service else nil
