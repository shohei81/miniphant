import { abortAllDurableObjects, evictDurableObject } from "cloudflare:test";
import { env, exports } from "cloudflare:workers";
import { afterEach, describe, expect, it } from "vitest";

import { relayHost } from "../src/index";
import { base64, makeHub, type TestHub } from "./hubs";

declare global {
	namespace Cloudflare {
		interface Env {
			HUB: DurableObjectNamespace;
			TEST_HUBS: string;
		}
	}
}

const [hubA, hubB, hub384] = JSON.parse(env.TEST_HUBS) as TestHub[];
const HOST = "relay.test";
let nextIp = 1;
const relay = (exports as unknown as { default: Fetcher }).default;

// Sockets left open by one test end with it.
afterEach(() => abortAllDurableObjects());

type Data = string | ArrayBuffer;

/** One end of a WebSocket to the relay, with what arrived queued. */
class Peer {
	private queue: Data[] = [];
	private waiting: ((data: Data) => void)[] = [];
	readonly closed: Promise<{ code: number; reason: string }>;

	constructor(readonly socket: WebSocket) {
		socket.accept();
		socket.binaryType = "arraybuffer";
		socket.addEventListener("message", (event) => {
			const waiter = this.waiting.shift();
			if (waiter) {
				waiter(event.data as Data);
			} else {
				this.queue.push(event.data as Data);
			}
		});
		const closed = Promise.withResolvers<{ code: number; reason: string }>();
		socket.addEventListener("close", (event) => closed.resolve({ code: event.code, reason: event.reason }));
		this.closed = closed.promise;
	}

	next(): Promise<Data> {
		const queued = this.queue.shift();
		if (queued !== undefined) {
			return Promise.resolve(queued);
		}
		const arrived = Promise.withResolvers<Data>();
		this.waiting.push(arrived.resolve);
		// A guard, not a wait: a test that expects a message fails here
		// instead of at Vitest's own timeout.
		setTimeout(() => arrived.reject(new Error("nothing arrived")), 2000);
		return arrived.promise;
	}

	async json(): Promise<Record<string, unknown>> {
		const data = await this.next();
		expect(typeof data).toBe("string");
		return JSON.parse(data as string);
	}

	async binary(): Promise<Uint8Array> {
		const data = await this.next();
		expect(data).toBeInstanceOf(ArrayBuffer);
		return new Uint8Array(data as ArrayBuffer);
	}
}

async function upgrade(path: string, headers: Record<string, string> = {}, ip = `198.51.100.${nextIp++}`) {
	const response = await relay.fetch(`https://${HOST}${path}`, {
		headers: { Upgrade: "websocket", "CF-Connecting-IP": ip, ...headers },
	});
	return { status: response.status, peer: response.webSocket ? new Peer(response.webSocket) : undefined };
}

function concat(...parts: Uint8Array[]): Uint8Array {
	const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
	let at = 0;
	for (const part of parts) {
		out.set(part, at);
		at += part.length;
	}
	return out;
}

function hexBytes(text: string): Uint8Array {
	return new Uint8Array(text.match(/../g)!.map((pair) => parseInt(pair, 16)));
}

function base64Bytes(text: string): Uint8Array {
	return Uint8Array.from(atob(text), (c) => c.charCodeAt(0));
}

async function sign(hub: TestHub, host: string, nonce: Uint8Array, id = hub.id): Promise<string> {
	const curve = hub.jwk.crv as "P-256" | "P-384";
	const key = await crypto.subtle.importKey("jwk", hub.jwk, { name: "ECDSA", namedCurve: curve }, false, ["sign"]);
	const message = concat(
		new TextEncoder().encode(`mphant-relay-register-v1\0${host}\0`),
		hexBytes(id),
		nonce,
	);
	const hash = curve === "P-384" ? "SHA-384" : "SHA-256";
	return base64(new Uint8Array(await crypto.subtle.sign({ name: "ECDSA", hash }, key, message)));
}

/** A device's admission value and the verifier its hub lists. */
async function device(): Promise<{ bearer: string; verifier: string }> {
	const admit = crypto.getRandomValues(new Uint8Array(32));
	const verifier = base64(new Uint8Array(await crypto.subtle.digest("SHA-256", admit)));
	const bearer = base64(admit).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
	return { bearer: `Bearer ${bearer}`, verifier };
}

/** Opens the hub's socket and answers the challenge as `mphd` does. */
async function register(hub: TestHub, admit: string[] = []): Promise<{ peer: Peer; nonce: Uint8Array }> {
	const { status, peer } = await upgrade(`/v1/hub/${hub.id}`);
	expect(status).toBe(101);
	const challenge = await peer!.json();
	expect(challenge.t).toBe("challenge");
	const nonce = base64Bytes(challenge.nonce as string);
	expect(nonce.length).toBe(32);
	peer!.socket.send(
		JSON.stringify({ t: "register", v: 1, cert: hub.cert, sig: await sign(hub, HOST, nonce), admit }),
	);
	// What the hub paces each pipe to: `RATE` bytes a second over 10 s.
	expect(await peer!.json()).toMatchObject({
		t: "registered",
		limits: { pipes: 3, rate: 100000, period_ms: 10000 },
	});
	return { peer: peer!, nonce };
}

/** A device's pipe, as the hub sees it opened. */
async function pipe(hub: TestHub, hubPeer: Peer, bearer: string): Promise<{ peer: Peer; c: number }> {
	const { status, peer } = await upgrade(`/v1/hub/${hub.id}/connect`, { Authorization: bearer });
	expect(status).toBe(101);
	const open = await hubPeer.json();
	expect(open.t).toBe("open");
	return { peer: peer!, c: open.c as number };
}

function tagged(c: number, ...bytes: number[]): Uint8Array {
	const frame = new Uint8Array(4 + bytes.length);
	new DataView(frame.buffer).setUint32(0, c);
	frame.set(bytes, 4);
	return frame;
}

describe("hub registration", () => {
	it("accepts a hub that proves it holds its certificate's key", async () => {
		for (const hub of [hubA, hub384]) {
			const { peer } = await register(hub);
			peer.socket.close(1000);
		}
	});

	it("names itself as mphd does, without the default port", async () => {
		const url = new URL(`https://${HOST}:443/v1/hub/${hubA.id}`);
		expect(relayHost(url, {})).toBe(HOST);
		expect(relayHost(url, { RELAY_HOST: "Relay.Example:443" })).toBe("relay.example");
		expect(relayHost(url, { RELAY_HOST: "relay.example:8443" })).toBe("relay.example:8443");

		// A hub that dialled the default port signs the name without it.
		const response = await relay.fetch(url, {
			headers: { Upgrade: "websocket", "CF-Connecting-IP": `198.51.100.${nextIp++}` },
		});
		expect(response.status).toBe(101);
		const peer = new Peer(response.webSocket!);
		const nonce = base64Bytes((await peer.json()).nonce as string);
		peer.socket.send(
			JSON.stringify({ t: "register", v: 1, cert: hubA.cert, sig: await sign(hubA, HOST, nonce), admit: [] }),
		);
		expect(await peer.json()).toMatchObject({ t: "registered" });
		peer.socket.close(1000);
	});

	it("refuses an answer that proves nothing", async () => {
		const stranger = await makeHub("P-256");
		const attempts: ((nonce: Uint8Array) => Promise<Record<string, unknown>>)[] = [
			// Signed for another relay, which passed its challenge on.
			async (nonce) => ({ cert: hubA.cert, sig: await sign(hubA, "other.example", nonce) }),
			// An answer to an earlier challenge, replayed.
			async () => ({ cert: hubA.cert, sig: await sign(hubA, HOST, new Uint8Array(32)) }),
			// Another key, with its own certificate, claiming the hub's id.
			async (nonce) => ({ cert: stranger.cert, sig: await sign(stranger, HOST, nonce, hubA.id) }),
			// The hub's certificate, signed with another key.
			async (nonce) => ({ cert: hubA.cert, sig: await sign(stranger, HOST, nonce, hubA.id) }),
			async () => ({ cert: "not base64!", sig: "" }),
		];
		for (const attempt of attempts) {
			const { peer } = await upgrade(`/v1/hub/${hubA.id}`);
			const nonce = base64Bytes((await peer!.json()).nonce as string);
			peer!.socket.send(JSON.stringify({ t: "register", v: 1, admit: [], ...(await attempt(nonce)) }));
			expect((await peer!.closed).code).toBe(4401);
		}
		// None of them got as far as admitting a device.
		const { bearer } = await device();
		expect((await upgrade(`/v1/hub/${hubA.id}/connect`, { Authorization: bearer })).status).toBe(503);
	});

	it("serves only the hubs it lists", async () => {
		const unlisted = await makeHub("P-256");
		expect((await upgrade(`/v1/hub/${unlisted.id}`)).status).toBe(403);
		expect((await upgrade(`/v1/hub/${unlisted.id}/connect`)).status).toBe(403);
		expect((await upgrade(`/v1/hub/${hubA.id.toUpperCase()}`)).status).toBe(404);
		expect((await relay.fetch(`https://${HOST}/v1/hub/${hubA.id}`)).status).toBe(426);
	});

	it("lets a newer registration take over, ending the older one's pipes", async () => {
		const phone = await device();
		const old = await register(hubB, [phone.verifier]);
		const { peer } = await pipe(hubB, old.peer, phone.bearer);
		const fresh = await register(hubB, [phone.verifier]);
		expect((await old.peer.closed).code).toBe(4409);
		expect((await peer.closed).code).toBe(1001);
		// The new registration admits devices.
		await pipe(hubB, fresh.peer, phone.bearer);
		fresh.peer.socket.close(1000);
	});
});

describe("device pipes", () => {
	it("admits only listed devices and carries frames both ways", async () => {
		const phone = await device();
		const stranger = await device();
		expect((await upgrade(`/v1/hub/${hubA.id}/connect`, { Authorization: phone.bearer })).status).toBe(503);
		const hub = await register(hubA, [phone.verifier]);
		expect((await upgrade(`/v1/hub/${hubA.id}/connect`, { Authorization: stranger.bearer })).status).toBe(403);
		expect((await upgrade(`/v1/hub/${hubA.id}/connect`)).status).toBe(403);
		expect((await upgrade(`/v1/hub/${hubA.id}/connect`, { Authorization: "Bearer x" })).status).toBe(403);

		const { peer, c } = await pipe(hubA, hub.peer, phone.bearer);
		expect(c).toBeGreaterThan(0);
		peer.socket.send(new Uint8Array([0, 1, 2, 3]));
		expect(await hub.peer.binary()).toEqual(tagged(c, 0, 1, 2, 3));
		hub.peer.socket.send(tagged(c, 1, 0, 0, 0, 9));
		expect(await peer.binary()).toEqual(new Uint8Array([1, 0, 0, 0, 9]));
		// Frames for connections that do not exist go nowhere.
		hub.peer.socket.send(tagged(c ^ 1, 0, 7));

		peer.socket.close(1000);
		expect(await hub.peer.json()).toEqual({ t: "close", c });

		// The hub ends a pipe.
		const second = await pipe(hubA, hub.peer, phone.bearer);
		hub.peer.socket.send(JSON.stringify({ t: "close", c: second.c }));
		expect((await second.peer.closed).code).toBe(1000);

		// The hub goes away: its pipes end, and devices hear it is offline.
		const third = await pipe(hubA, hub.peer, phone.bearer);
		hub.peer.socket.close(1000);
		expect((await third.peer.closed).code).toBe(1001);
		expect((await upgrade(`/v1/hub/${hubA.id}/connect`, { Authorization: phone.bearer })).status).toBe(503);
	});

	it("closes a revoked device's pipe and refuses it from then on", async () => {
		const phone = await device();
		const tablet = await device();
		const hub = await register(hub384, [phone.verifier, tablet.verifier]);
		const kept = await pipe(hub384, hub.peer, tablet.bearer);
		const revoked = await pipe(hub384, hub.peer, phone.bearer);
		hub.peer.socket.send(JSON.stringify({ t: "admit", set: [tablet.verifier] }));
		expect((await revoked.peer.closed).code).toBe(4403);
		expect(await hub.peer.json()).toEqual({ t: "close", c: revoked.c });
		expect((await upgrade(`/v1/hub/${hub384.id}/connect`, { Authorization: phone.bearer })).status).toBe(403);
		kept.peer.socket.send(new Uint8Array([0, 42]));
		expect(await hub.peer.binary()).toEqual(tagged(kept.c, 0, 42));
		hub.peer.socket.close(1000);
	});

	it("keeps the hub and its list while the object is out of memory", async () => {
		const phone = await device();
		const hub = await register(hubA, [phone.verifier]);
		await evictDurableObject(env.HUB.get(env.HUB.idFromName(hubA.id)));
		const { peer, c } = await pipe(hubA, hub.peer, phone.bearer);
		peer.socket.send(new Uint8Array([0, 5]));
		expect(await hub.peer.binary()).toEqual(tagged(c, 0, 5));
		hub.peer.socket.close(1000);
	});
});

describe("limits", () => {
	it("refuses pipes beyond the limit", async () => {
		const phone = await device();
		const hub = await register(hubB, [phone.verifier]);
		for (let i = 0; i < 3; i++) {
			await pipe(hubB, hub.peer, phone.bearer);
		}
		expect((await upgrade(`/v1/hub/${hubB.id}/connect`, { Authorization: phone.bearer })).status).toBe(429);
		hub.peer.socket.close(1000);
	});

	it("closes on a frame too large or a pipe over its rate", async () => {
		const phone = await device();
		const hub = await register(hubA, [phone.verifier]);
		const big = await pipe(hubA, hub.peer, phone.bearer);
		big.peer.socket.send(new Uint8Array(70_001));
		expect((await big.peer.closed).code).toBe(4400);
		expect(await hub.peer.json()).toEqual({ t: "close", c: big.c });

		// 100,000 B/s over 10 s is 1,000,000 bytes; 16 full frames are more.
		const fast = await pipe(hubA, hub.peer, phone.bearer);
		const frame = new Uint8Array(1 + 64 * 1024);
		for (let i = 0; i < 16; i++) {
			fast.peer.socket.send(frame);
		}
		expect((await fast.peer.closed).code).toBe(4429);
		let received = 0;
		for (; ;) {
			const next = await hub.peer.next();
			if (typeof next === "string") {
				expect(JSON.parse(next)).toEqual({ t: "close", c: fast.c });
				break;
			}
			received += next.byteLength - 4;
		}
		expect(received).toBeLessThanOrEqual(1_000_000);
		hub.peer.socket.close(1000);
	});

	it("limits connection attempts from one address", async () => {
		const ip = "203.0.113.9";
		const statuses = [];
		for (let i = 0; i < 21; i++) {
			statuses.push((await upgrade(`/v1/hub/${hub384.id}/connect`, {}, ip)).status);
		}
		expect(statuses.slice(0, 20).every((status) => status === 403 || status === 503)).toBe(true);
		expect(statuses[20]).toBe(429);
	});
});
