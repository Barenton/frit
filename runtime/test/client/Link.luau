--!strict
-- The test build's stand-in for the engine on the client. See `Memory`.

local Memory = require("../Memory")

export type Connection = Memory.Connection
export type Reliable = Memory.ClientRemote
export type Unreliable = Memory.ClientRemote
export type Timer = Memory.Timer

return Memory.Client
