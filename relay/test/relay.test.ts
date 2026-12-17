import { abortAllDurableObjects, evictDurableObject, runInDurableObject } from "cloudflare:test";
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

describe("remote MCP", () => {
	const token = (n: number) => `mphmcp_${n.toString(16).padStart(64, "0")}`;

	/** A POST to the hub's MCP endpoint, as a remote agent sends it. */
	function post(hub: TestHub, bearer: string | undefined, body = '{"jsonrpc":"2.0","id":1,"method":"ping"}', extra: Record<string, string> = {}) {
		const headers: Record<string, string> = { "Content-Type": "application/json", Cookie: "c=1", ...extra };
		if (bearer) {
			headers.Authorization = `Bearer ${bearer}`;
		}
		return relay.fetch(`https://${HOST}/mcp/${hub.id}`, { method: "POST", headers, body });
	}

	/** The status of an answer, read to its end as a client reads it. */
	async function read(answer: Promise<Response>): Promise<number> {
		const response = await answer;
		await response.text();
		return response.status;
	}

	/**
	 * Turns MCP on or off for the hub, as `mphd` does, and waits until the
	 * relay has taken it. A message on the hub's socket and a request to the
	 * relay travel apart, so a request sent right after the message may
	 * reach the relay first; a test that assumed otherwise failed whenever
	 * the machine was busy (#94). Each look goes through the object's own
	 * queue, behind whatever reached it before, so no clock is involved.
	 */
	async function setMcp(hub: TestHub, hubPeer: Peer, on: boolean) {
		hubPeer.socket.send(JSON.stringify({ t: "mcp", on }));
		const object = env.HUB.get(env.HUB.idFromName(hub.id));
		while (
			!(await runInDurableObject(object, (_, state) =>
				state.getWebSockets("hub").some((socket) => {
					const seen = socket.deserializeAttachment() as { registered: boolean; mcp?: boolean };
					return seen.registered && seen.mcp === on;
				}),
			))
		) {
			// Not taken yet: look again.
		}
	}

	/** The next `count` requests the hub hears, by the token each carries:
	 * requests sent at once may reach the hub in any order. */
	async function requestsByToken(hubPeer: Peer, count: number): Promise<Map<string, Record<string, unknown>>> {
		const heard = new Map<string, Record<string, unknown>>();
		for (let i = 0; i < count; i++) {
			const request = await hubPeer.json();
			expect(request.t).toBe("mcp_request");
			heard.set(((request.headers as Record<string, string>).authorization ?? "").replace(/^Bearer /, ""), request);
		}
		return heard;
	}

	/** Answers the next request the hub hears with `status` and `body`. */
	async function answer(hubPeer: Peer, status = 200, body = '{"jsonrpc":"2.0","id":1,"result":{}}') {
		const request = await hubPeer.json();
		expect(request.t).toBe("mcp_request");
		hubPeer.socket.send(JSON.stringify({ t: "mcp_head", r: request.r, status, headers: { "content-type": "application/json", "set-cookie": "x" } }));
		hubPeer.socket.send(JSON.stringify({ t: "mcp_data", r: request.r, data: body.slice(0, 5) }));
		hubPeer.socket.send(JSON.stringify({ t: "mcp_data", r: request.r, data: body.slice(5) }));
		hubPeer.socket.send(JSON.stringify({ t: "mcp_end", r: request.r }));
		return request;
	}

	it("passes requests on only once the hub turned MCP on, and only from a relay marked as its owner's", async () => {
		// Not connected, then connected with MCP off, as every hub starts.
		expect((await post(hubA, token(1))).status).toBe(503);
		const { status, peer } = await upgrade(`/v1/hub/${hubA.id}`);
		expect(status).toBe(101);
		const nonce = base64Bytes((await peer!.json()).nonce as string);
		peer!.socket.send(JSON.stringify({ t: "register", v: 1, cert: hubA.cert, sig: await sign(hubA, HOST, nonce), admit: [] }));
		expect(await peer!.json()).toMatchObject({ t: "registered", mcp: true });
		const off = await post(hubA, token(1));
		expect(off.status).toBe(403);
		expect(await off.text()).toBe("MCP is off for this hub\n");

		await setMcp(hubA, peer!, true);
		const asked = post(hubA, token(1), '{"jsonrpc":"2.0","id":1,"method":"ping"}', { Origin: "https://evil.example" });
		const request = await answer(peer!);
		// Only what MCP needs reaches the hub, Origin included for the hub
		// to refuse; cookies and the like do not.
		expect(request).toMatchObject({
			method: "POST",
			body: '{"jsonrpc":"2.0","id":1,"method":"ping"}',
			headers: { authorization: `Bearer ${token(1)}`, "content-type": "application/json", origin: "https://evil.example" },
		});
		expect(Object.keys(request.headers as object).sort()).toEqual(["authorization", "content-type", "origin"]);
		const answered = await asked;
		expect(answered.status).toBe(200);
		expect(answered.headers.get("content-type")).toBe("application/json");
		expect(answered.headers.get("set-cookie")).toBeNull();
		expect(await answered.text()).toBe('{"jsonrpc":"2.0","id":1,"result":{}}');

		// A client that goes away mid-stream: the hub hears of it, to drop
		// the call.
		const leaving = post(hubA, token(1));
		const waiting = await peer!.json();
		peer!.socket.send(JSON.stringify({ t: "mcp_head", r: waiting.r, status: 200, headers: { "content-type": "text/event-stream" } }));
		peer!.socket.send(JSON.stringify({ t: "mcp_data", r: waiting.r, data: ": waiting\n\n" }));
		const stream = await leaving;
		expect(stream.headers.get("content-type")).toBe("text/event-stream");
		const reader = stream.body!.getReader();
		expect(new TextDecoder().decode((await reader.read()).value)).toBe(": waiting\n\n");
		await reader.cancel();
		expect(await peer!.json()).toEqual({ t: "mcp_cancel", r: waiting.r });

		// What cannot be a token, or a body over the limit, never reaches the hub.
		expect((await post(hubA, undefined)).status).toBe(401);
		expect((await post(hubA, "mphmcp_short")).status).toBe(401);
		expect((await post(hubA, token(1), "x".repeat(1001))).status).toBe(413);

		// Off again.
		await setMcp(hubA, peer!, false);
		expect((await post(hubA, token(1))).status).toBe(403);

		// Not for hubs it does not list, nor from a relay not marked as its
		// owner's, whatever the hub says.
		const unlisted = await makeHub("P-256");
		expect((await post(unlisted, token(1))).status).toBe(404);
		await setMcp(hubA, peer!, true);
		const worker = (await import("../src/index")).default;
		const shared = { ...env, SELF_DEPLOYED: "" } as unknown as Parameters<typeof worker.fetch>[1];
		const refused = await worker.fetch(
			new Request(`https://${HOST}/mcp/${hubA.id}`, { method: "POST", headers: { Authorization: `Bearer ${token(1)}` } }),
			shared,
		);
		expect(refused.status).toBe(404);
		peer!.socket.close(1000);
	});

	it("limits requests per token and at once, and ends what the hub leaves unanswered", async () => {
		const hub = await register(hubB);
		await setMcp(hubB, hub.peer, true);
		for (let i = 0; i < 5; i++) {
			const asked = post(hubB, token(2));
			await answer(hub.peer);
			expect(await read(asked)).toBe(200);
		}
		const over = await post(hubB, token(2));
		expect(over.status).toBe(429);
		expect(over.headers.get("retry-after")).toBe("60");
		// Another client is not held back by the first.
		const other = post(hubB, token(3));
		await answer(hub.peer);
		expect(await read(other)).toBe(200);

		// Two at once; a third waits for neither.
		const first = post(hubB, token(4));
		const second = post(hubB, token(5));
		const heard = await requestsByToken(hub.peer, 2);
		expect((await post(hubB, token(6))).status).toBe(429);
		// The hub ends the first without a head: the client hears it failed.
		hub.peer.socket.send(JSON.stringify({ t: "mcp_end", r: heard.get(token(4))!.r }));
		expect((await first).status).toBe(502);
		// The hub goes away: what still waits on it fails too.
		hub.peer.socket.close(1000);
		expect((await second).status).toBe(502);
	});

	it("leaves device pipes as they are", async () => {
		const phone = await device();
		const hub = await register(hub384, [phone.verifier]);
		await setMcp(hub384, hub.peer, true);
		const { peer, c } = await pipe(hub384, hub.peer, phone.bearer);

		// An MCP exchange in between reaches the hub as text and the device
		// not at all; the pipe carries its frames as before.
		const asked = post(hub384, token(7));
		await answer(hub.peer);
		expect(await read(asked)).toBe(200);
		peer.socket.send(new Uint8Array([0, 1, 2]));
		expect(await hub.peer.binary()).toEqual(tagged(c, 0, 1, 2));
		hub.peer.socket.send(tagged(c, 0, 9));
		expect(await peer.binary()).toEqual(new Uint8Array([0, 9]));

		// The MCP path opens no pipe, and a device secret is no MCP token.
		expect((await post(hub384, phone.bearer.slice(7))).status).toBe(401);
		const upgraded = await relay.fetch(`https://${HOST}/mcp/${hub384.id}`, {
			headers: { Upgrade: "websocket", Authorization: phone.bearer },
		});
		expect(upgraded.webSocket).toBeNull();
		expect(upgraded.status).toBe(401);
		hub.peer.socket.close(1000);
		expect((await peer.closed).code).toBe(1001);
	});
});
