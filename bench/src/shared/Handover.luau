--!strict

-- Stands in for `Instance` in the generated code of a subject that creates its own
-- remotes. The harness offers remotes it has already connected to, and the subject is
-- given one the first time it asks for a new instance of that class. Anything else it asks
-- for is made as usual. `generate.sh` puts this module in the place of `Instance`.

local offered: { Instance } = {}

local function offer(instance: Instance)
	table.insert(offered, instance)
end

local function new(className: string): Instance
	for index, instance in offered do
		if instance.ClassName == className then
			table.remove(offered, index)
			return instance
		end
	end
	return Instance.new(className)
end

return table.freeze({
	Offer = offer,
	-- Spelled as `Instance.new` is, because generated code calls it under that name.
	new = new,
})
