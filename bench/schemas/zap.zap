opt server_output = "../generated/zap/Server.luau"
opt client_output = "../generated/zap/Client.luau"
opt remote_scope = "BENCH_ZAP"
opt casing = "PascalCase"
opt manual_event_loop = true

type Item = struct {
	id: u32,
	amount: u16,
	slot: u8
}

event SmallCommand = {
	from: Client,
	type: Reliable,
	call: ManyAsync,
	data: (Id: u32)
}

event Movement = {
	from: Server,
	type: Unreliable,
	call: ManyAsync,
	data: (Entity: u16, Position: Vector3, Yaw: f32)
}

event Input = {
	from: Client,
	type: Unreliable,
	call: ManyAsync,
	data: (Throttle: f32, Steer: f32, Buttons: u8)
}

event Inventory = {
	from: Server,
	type: Reliable,
	call: ManyAsync,
	data: (Items: Item[0..128])
}

event ChatToServer = {
	from: Client,
	type: Reliable,
	call: ManyAsync,
	data: (Text: string.binary(0..200))
}

event ChatToClient = {
	from: Server,
	type: Reliable,
	call: ManyAsync,
	data: (Text: string.binary(0..200))
}
