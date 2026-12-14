--!strict
-- The test build's stand-in for the engine on the server. See `Memory`.

local Memory = require("../Memory")

export type Connection = Memory.Connection
export type Scope = Memory.Scope
export type Reliable = Memory.ServerRemote
export type Unreliable = Memory.ServerRemote

return Memory.Server
