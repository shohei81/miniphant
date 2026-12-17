import { abortAllDurableObjects, evictDurableObject, runInDurableObject } from "cloudflare:test";
import { env, exports } from "cloudflare:workers";
import { afterEach, describe, expect, it } from "vitest";

import worker, { relayHost } from "../src/index";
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
	async function setMcp(hub: TestHub, hubPeer: Peer, on: boolean, oauth = false) {
		hubPeer.socket.send(JSON.stringify({ t: "mcp", on, oauth }));
		const object = env.HUB.get(env.HUB.idFromName(hub.id));
		while (
			!(await runInDurableObject(object, (_, state) =>
				state.getWebSockets("hub").some((socket) => {
					const seen = socket.deserializeAttachment() as { registered: boolean; mcp?: boolean; oauth?: boolean };
					return seen.registered && seen.mcp === on && (seen.oauth ?? false) === (on && oauth);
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
		// A web page has no business here: refused before the hub.
		expect((await post(hubA, token(1), undefined, { Origin: "https://evil.example" })).status).toBe(403);
		const asked = post(hubA, token(1), '{"jsonrpc":"2.0","id":1,"method":"ping"}', { "MCP-Protocol-Version": "2025-06-18" });
		const request = await answer(peer!);
		// Only what MCP needs reaches the hub; cookies and the like do not.
		expect(request).toMatchObject({
			method: "POST",
			body: '{"jsonrpc":"2.0","id":1,"method":"ping"}',
			headers: { authorization: `Bearer ${token(1)}`, "content-type": "application/json", "mcp-protocol-version": "2025-06-18" },
		});
		expect(Object.keys(request.headers as object).sort()).toEqual(["authorization", "content-type", "mcp-protocol-version"]);
		expect(request).not.toHaveProperty("path");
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

		// Five at once; a sixth waits for none of them.
		const [first, ...rest] = [4, 5, 6, 7, 8].map((n) => post(hubB, token(n)));
		const heard = await requestsByToken(hub.peer, 5);
		const busy = await post(hubB, token(9));
		expect(busy.status).toBe(429);
		expect(busy.headers.get("retry-after")).toBe("5");
		// The hub ends the first without a head: the client hears it failed.
		hub.peer.socket.send(JSON.stringify({ t: "mcp_end", r: heard.get(token(4))!.r }));
		expect((await first).status).toBe(502);
		// The hub goes away: what still waits on it fails too.
		hub.peer.socket.close(1000);
		expect((await Promise.all(rest)).map((answered) => answered.status)).toEqual([502, 502, 502, 502]);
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
		expect(upgraded.status).toBe(405);
		hub.peer.socket.close(1000);
		expect((await peer.closed).code).toBe(1001);
	});

	describe("OAuth through the relay", () => {
		const accessToken = (n: number) => `mphat_${n.toString(16).padStart(64, "0")}`;
		const FORM = { "Content-Type": "application/x-www-form-urlencoded" };

		/** A request to one of the hub's OAuth routes, by its `path` as the
		 * hub hears it: the metadata documents before `/mcp/<hub id>`, the
		 * rest under it. */
		function oauth(hub: TestHub, path: string, init: RequestInit & { query?: string } = {}) {
			const at = path.startsWith("/.well-known/") ? `${path}/mcp/${hub.id}` : `/mcp/${hub.id}${path}`;
			const query = init.query === undefined ? "" : `?${init.query}`;
			return relay.fetch(`https://${HOST}${at}${query}`, { redirect: "manual", ...init });
		}

		/** Answers `request` as the hub does, with a whole body. */
		function reply(hubPeer: Peer, request: Record<string, unknown>, status: number, headers: Record<string, string>, body = "") {
			hubPeer.socket.send(JSON.stringify({ t: "mcp_head", r: request.r, status, headers }));
			if (body) {
				hubPeer.socket.send(JSON.stringify({ t: "mcp_data", r: request.r, data: body }));
			}
			hubPeer.socket.send(JSON.stringify({ t: "mcp_end", r: request.r }));
		}

		it("passes OAuth's routes on, with their path and query, only to a hub that serves them", async () => {
			const hub = await register(hubA);
			const metadata = "/.well-known/oauth-protected-resource";
			// MCP on, from a hub older than OAuth through the relay: its
			// routes do not exist, and a first request without a token is
			// answered here.
			await setMcp(hubA, hub.peer, true);
			expect((await oauth(hubA, metadata)).status).toBe(404);
			expect((await post(hubA, undefined)).status).toBe(401);

			await setMcp(hubA, hub.peer, true, true);
			// The metadata documents: no query, no credential passed on.
			const document = oauth(hubA, metadata, { query: "x=1", headers: { Authorization: "Bearer x", Cookie: "c=1" } });
			const asked = await hub.peer.json();
			expect(asked).toMatchObject({ t: "mcp_request", method: "GET", path: metadata, body: "", headers: {} });
			expect(asked).not.toHaveProperty("query");
			reply(hub.peer, asked, 200, { "content-type": "application/json" }, '{"resource":"r"}');
			expect(await (await document).json()).toEqual({ resource: "r" });
			const server = oauth(hubA, "/.well-known/oauth-authorization-server");
			reply(hub.peer, (await hub.peer.json()) as never, 200, {});
			expect((await server).status).toBe(200);

			// The sign-in page, opened by a browser: its query and Origin go
			// on, its cookies do not; the hub's redirect and page headers
			// come back, its cookies do not.
			const page = oauth(hubA, "/authorize", {
				query: "response_type=code&state=a%20b",
				headers: { Origin: "https://vendor.example", Cookie: "c=1" },
			});
			const signIn = await hub.peer.json();
			expect(signIn).toMatchObject({ path: "/authorize", query: "response_type=code&state=a%20b", headers: { origin: "https://vendor.example" } });
			expect(Object.keys(signIn.headers as object)).toEqual(["origin"]);
			const pageHeaders = {
				location: "https://vendor.example/cb?code=c",
				"content-security-policy": "default-src 'none'",
				"x-frame-options": "DENY",
				"referrer-policy": "no-referrer",
				"cache-control": "no-store",
				"set-cookie": "s=1",
			};
			reply(hub.peer, signIn, 303, pageHeaders);
			const redirected = await page;
			expect(redirected.status).toBe(303);
			for (const [name, value] of Object.entries(pageHeaders)) {
				expect(redirected.headers.get(name)).toBe(name === "set-cookie" ? null : value);
			}
			const wait = oauth(hubA, "/authorize/wait", { query: "id=abc" });
			const waiting = await hub.peer.json();
			expect(waiting).toMatchObject({ path: "/authorize/wait", query: "id=abc" });
			reply(hub.peer, waiting, 200, { "content-type": "text/html; charset=utf-8" }, "<p>wait</p>");
			expect(await (await wait).text()).toBe("<p>wait</p>");

			// The token and revocation endpoints: the form, and the client's
			// own Basic credentials when it has a secret.
			const basic = `Basic ${btoa("mphc_1:mphcs_2")}`;
			const token = oauth(hubA, "/token", { method: "POST", headers: { ...FORM, Authorization: basic }, body: "grant_type=x" });
			const redeem = await hub.peer.json();
			expect(redeem).toMatchObject({ method: "POST", path: "/token", body: "grant_type=x", headers: { authorization: basic } });
			reply(hub.peer, redeem, 200, { "content-type": "application/json", pragma: "no-cache" }, "{}");
			expect((await token).headers.get("pragma")).toBe("no-cache");
			const revoke = oauth(hubA, "/revoke", { method: "POST", headers: FORM, body: "token=t" });
			const revoking = await hub.peer.json();
			expect(revoking).toMatchObject({ path: "/revoke", body: "token=t" });
			expect(revoking.headers).not.toHaveProperty("authorization");
			reply(hub.peer, revoking, 200, {});
			expect((await revoke).status).toBe(200);

			// A client's first request, without a token, goes to the hub,
			// whose 401 says where to sign in; without its body.
			const first = post(hubA, undefined, '{"jsonrpc":"2.0","id":1,"method":"initialize"}');
			const unauthenticated = await hub.peer.json();
			expect(unauthenticated).toMatchObject({ method: "POST", body: "" });
			expect(unauthenticated).not.toHaveProperty("path");
			expect(unauthenticated.headers).not.toHaveProperty("authorization");
			const challenge = 'Bearer resource_metadata="https://relay.test/.well-known/oauth-protected-resource/mcp/x", scope="mcp"';
			reply(hub.peer, unauthenticated, 401, { "www-authenticate": challenge });
			expect((await first).headers.get("www-authenticate")).toBe(challenge);
			// An access token is a client token like the other kind.
			const call = post(hubA, accessToken(1));
			expect(await answer(hub.peer)).toMatchObject({ headers: { authorization: `Bearer ${accessToken(1)}` } });
			expect(await read(call)).toBe(200);

			// Off: the routes close with `/mcp`.
			await setMcp(hubA, hub.peer, false);
			expect((await oauth(hubA, metadata)).status).toBe(403);
			hub.peer.socket.close(1000);
		});

		it("refuses before the hub what has no business on OAuth's routes", async () => {
			const hub = await register(hubA);
			await setMcp(hubA, hub.peer, true, true);
			const statuses = async (asked: Promise<Response>[]) => Promise.all(asked.map(async (answer) => (await answer).status));
			const evil = { Origin: "https://evil.example" };

			// Each route takes its own method.
			const wrong = await oauth(hubA, "/.well-known/oauth-authorization-server", { method: "POST", headers: FORM, body: "" });
			expect([wrong.status, wrong.headers.get("allow")]).toEqual([405, "GET"]);
			const get = await oauth(hubA, "/token");
			expect([get.status, get.headers.get("allow")]).toEqual([405, "POST"]);
			expect((await relay.fetch(`https://${HOST}/mcp/${hubA.id}`)).status).toBe(405);
			// A web page, anywhere but the sign-in pages.
			expect(
				await statuses([
					oauth(hubA, "/.well-known/oauth-protected-resource", { headers: evil }),
					oauth(hubA, "/token", { method: "POST", headers: { ...FORM, ...evil }, body: "a=1" }),
					oauth(hubA, "/revoke", { method: "POST", headers: { ...FORM, ...evil }, body: "a=1" }),
					post(hubA, accessToken(1), undefined, evil),
				]),
			).toEqual([403, 403, 403, 403]);
			// Token and revocation requests are small forms with the client's
			// own credentials at most.
			expect(
				await statuses([
					oauth(hubA, "/token", { method: "POST", headers: { "Content-Type": "application/json" }, body: "{}" }),
					oauth(hubA, "/token", { method: "POST", headers: FORM, body: "a=" + "x".repeat(16 * 1024) }),
					oauth(hubA, "/revoke", { method: "POST", headers: { ...FORM, Authorization: `Bearer ${accessToken(1)}` }, body: "a=1" }),
				]),
			).toEqual([415, 413, 400]);
			// On `/mcp`, only client tokens: no refresh token, client secret
			// or anything else that is not one.
			const refresh = `mphrt_${"0".repeat(64)}`;
			const secret = `mphcs_${"0".repeat(64)}`;
			const short = `mphat_${"0".repeat(63)}`;
			expect(await statuses([post(hubA, refresh), post(hubA, secret), post(hubA, short)])).toEqual([401, 401, 401]);
			// None of it reached the hub: the next thing it hears is this.
			const next = oauth(hubA, "/authorize/wait", { query: "id=1" });
			const heard = await hub.peer.json();
			expect(heard).toMatchObject({ path: "/authorize/wait" });
			reply(hub.peer, heard, 200, {});
			expect((await next).status).toBe(200);

			// Not for hubs it does not list, nor from a relay not marked as
			// its owner's.
			const unlisted = await makeHub("P-256");
			expect((await oauth(unlisted, "/.well-known/oauth-protected-resource")).status).toBe(404);
			const shared = { ...env, SELF_DEPLOYED: "" } as unknown as Parameters<typeof worker.fetch>[1];
			const refused = await worker.fetch(
				new Request(`https://${HOST}/.well-known/oauth-protected-resource/mcp/${hubA.id}`),
				shared,
			);
			expect(refused.status).toBe(404);
			hub.peer.socket.close(1000);
		});

		it("limits OAuth's routes per hub, by the minute and at once, beside each token's", async () => {
			const hub = await register(hubB);
			await setMcp(hubB, hub.peer, true, true);

			// Four sign-in pages held at once; a fifth waits for none, while
			// a client with a token still gets the last place of five.
			const held = [1, 2, 3, 4].map((n) => oauth(hubB, "/authorize/wait", { query: `id=${n}` }));
			const waiting = await Promise.all(held.map(() => hub.peer.json()));
			const fifth = await oauth(hubB, "/authorize/wait", { query: "id=5" });
			expect([fifth.status, fifth.headers.get("retry-after")]).toEqual([429, "5"]);
			const tokenless = await post(hubB, undefined);
			expect(tokenless.status).toBe(429);
			const call = post(hubB, accessToken(1));
			const forwarded = await hub.peer.json();
			expect((await post(hubB, accessToken(2))).status).toBe(429);
			reply(hub.peer, forwarded, 200, {});
			expect(await read(call)).toBe(200);
			for (const request of waiting) {
				reply(hub.peer, request, 200, {});
			}
			expect(await Promise.all(held.map(read))).toEqual([200, 200, 200, 200]);

			// Eight a minute: four are counted, four more go on.
			for (let i = 0; i < 4; i++) {
				const asked = oauth(hubB, "/.well-known/oauth-protected-resource");
				reply(hub.peer, await hub.peer.json(), 200, {});
				expect(await read(asked)).toBe(200);
			}
			const over = await oauth(hubB, "/token", { method: "POST", headers: FORM, body: "a=1" });
			expect([over.status, over.headers.get("retry-after")]).toEqual([429, "60"]);
			// A first request without a token counts the same.
			expect((await post(hubB, undefined)).status).toBe(429);

			// Clients with tokens are counted each on their own, an access
			// token like the other kind.
			for (let i = 0; i < 4; i++) {
				const asked = post(hubB, accessToken(1));
				await answer(hub.peer);
				expect(await read(asked)).toBe(200);
			}
			expect((await post(hubB, accessToken(1))).status).toBe(429);
			const other = post(hubB, token(1));
			await answer(hub.peer);
			expect(await read(other)).toBe(200);
			hub.peer.socket.close(1000);
		});
	});
});
