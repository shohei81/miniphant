// The relay as it is, wrapped for the end-to-end run (run.mjs) so that it can
// be made to misbehave the way a hostile operator could, and so the run can
// look at every byte it carried. Never deployed: only `wrangler dev` with
// test/e2e/wrangler.jsonc loads it.
//
// MODE "": honest, but keeps a copy of what passes.
// MODE "flip": flips one bit of what a hub sends once its device has sent
//   two frames, that is after the device's secret went out.
// MODE "crosswire": joins devices to the hub CROSS_TO instead of the one
//   they asked for, presenting CROSS_BEARER, an admission value valid there.

import relay, { HubRelay, type Env } from "../../src/index";

interface E2eEnv extends Env {
	MODE?: string;
	CROSS_TO?: string;
	CROSS_BEARER?: string;
}

export class HostileRelay extends HubRelay {
	private readonly instance = crypto.randomUUID();
	private carried: Uint8Array[] = [];
	private deviceFrames = 0;
	private flipped = false;

	async fetch(request: Request): Promise<Response> {
		const url = new URL(request.url);
		if (url.pathname.startsWith("/e2e/scan/")) {
			const needles = (url.searchParams.get("for") ?? "").split(",").filter(Boolean);
			const all = new Uint8Array(this.carried.reduce((n, b) => n + b.length, 0));
			let at = 0;
			for (const bytes of this.carried) {
				all.set(bytes, at);
				at += bytes.length;
			}
			const text = new TextDecoder("latin1").decode(all);
			const found = Object.fromEntries(needles.map((n) => [n, text.split(n).length - 1]));
			return Response.json({ instance: this.instance, bytes: all.length, found, flipped: this.flipped });
		}
		return super.fetch(request);
	}

	async webSocketMessage(socket: WebSocket, message: string | ArrayBuffer): Promise<void> {
		if (typeof message !== "string") {
			const role = (socket.deserializeAttachment() as { role: string }).role;
			const bytes = new Uint8Array(message.slice(0));
			// Hub frames start with the connection id.
			const data = role === "hub" ? bytes.subarray(5) : bytes.subarray(1);
			if (bytes[role === "hub" ? 4 : 0] === 0) {
				this.carried.push(data.slice());
				if (role === "device") {
					this.deviceFrames += 1;
				}
			}
			const env = this.env as E2eEnv;
			if (env.MODE === "flip" && role === "hub" && bytes[4] === 0 && this.deviceFrames >= 2 && !this.flipped) {
				this.flipped = true;
				bytes[bytes.length - 1] ^= 1;
				return super.webSocketMessage(socket, bytes.buffer);
			}
		}
		return super.webSocketMessage(socket, message);
	}
}

export default {
	async fetch(request: Request, env: E2eEnv): Promise<Response> {
		const url = new URL(request.url);
		const scan = url.pathname.match(/^\/e2e\/scan\/([0-9a-f]{64})$/);
		if (scan) {
			return env.HUB.get(env.HUB.idFromName(scan[1])).fetch(request);
		}
		const device = url.pathname.match(/^\/v1\/hub\/([0-9a-f]{64})\/connect$/);
		if (device && env.MODE === "crosswire" && env.CROSS_TO && env.CROSS_BEARER) {
			const headers = new Headers(request.headers);
			headers.set("Authorization", env.CROSS_BEARER);
			const elsewhere = new URL(request.url);
			elsewhere.pathname = `/v1/hub/${env.CROSS_TO}/connect`;
			return relay.fetch(new Request(elsewhere, { headers }), env);
		}
		return relay.fetch(request, env);
	},
} satisfies ExportedHandler<E2eEnv>;
