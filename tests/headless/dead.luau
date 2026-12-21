--!strict
-- A decoder of more than three arguments ends with a call to its encoder inside `if false
-- then`, there only for the type checker. This checks that the compiler drops those
-- branches: every message module compiles to the same bytecode with them blanked out, at the
-- optimization levels Roblox uses. `tests/headless.sh` builds the modules and runs it.

local fs = (require :: any)("@lune/fs")
local luau = (require :: any)("@lune/luau")

local MODULES = "net/shared/Messages"

-- The source with each `if false then` block replaced by as many empty lines, so that line
-- numbers, and with them the debug information, stay the same.
local function blanked(source: string): (string, number)
	local lines = string.split(source, "\n")
	local closing: string? = nil
	local blocks = 0
	for index, line in lines do
		if closing then
			lines[index] = ""
			if line == closing then
				closing = nil
			end
		else
			local indent = string.match(line, "^(%s*)if false then$")
			if indent then
				closing = `{indent}end`
				blocks += 1
				lines[index] = ""
			end
		end
	end
	assert(closing == nil, "a branch was not closed")
	return table.concat(lines, "\n"), blocks
end

local total = 0
for _, name in fs.readDir(MODULES) do
	local path = `{MODULES}/{name}`
	if fs.isFile(path) and string.sub(name, -5) == ".luau" then
		local source = fs.readFile(path)
		local without, blocks = blanked(source)
		total += blocks
		for level = 1, 2 do
			for debugLevel = 0, 2 do
				local options = { optimizationLevel = level, debugLevel = debugLevel }
				if luau.compile(source, options) ~= luau.compile(without, options) then
					error(`{name}: a type check is compiled at -O{level} -g{debugLevel}`)
				end
			end
		end
	end
end
assert(total > 0, "no module has a type check to drop")
print(`pass: {total} type checks in decoders compile to nothing at -O1 and -O2`)
