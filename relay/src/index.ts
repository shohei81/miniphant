// The Miniphant relay: joins a device to a hub that it cannot reach
// directly. Hub and device each open a WebSocket here; one Durable Object
// per hub copies frames between them.
//
// The relay is trusted with availability only. What passes through it is the
// device's TLS session, pinned to the hub's certificate, so it carries
// ciphertext it cannot read or change. It never holds anything that opens a
// hub: the hub proves who it is with its certificate's key, and devices are
// admitted by a value derived one way from what the hub stores. See
// docs/relay.md in the Miniphant repository for the protocol and the
// security argument.
//
// The object keeps no storage. Everything it needs lives in the attachments
// of its WebSockets, which survive hibernation, so it can leave memory while
// sockets stay connected.
//
// One exception to "ciphertext only", off unless both sides opt in: a relay
// deployed by its hubs' owner (SELF_DEPLOYED) may serve a hub's remote MCP
// endpoint at /mcp/<hub id>, once that hub has said it wants it (`mphd relay
// mcp on`). The relay then terminates the MCP client's TLS and passes each
// request to the hub as a control message on the hub's socket, so it sees
// MCP requests and answers. A hub that says it serves OAuth also gets the
// OAuth routes beside that URL (metadata, sign-in pages, token and
// revocation endpoints), told apart by a `path`. Device pipes are untouched
// by this. See docs/remote-mcp.md.

import { DurableObject } from "cloudflare:workers";

export interface Env {
	HUB: DurableObjectNamespace<HubRelay>;
	/** Hub ids this relay serves, separated by commas or spaces. Empty: none. */
	HUBS?: string;
	/** The name hubs sign at registration; by default the request's host. */
	RELAY_HOST?: string;
	/** Devices connected to one hub at once. */
	PIPES?: string;
	/** Largest message in bytes; larger ones close the socket with 4400. */
	FRAME?: string;
	/** Bytes a second per pipe and direction, averaged over 10 s. */
	RATE?: string;
	/** Devices a hub may admit. */
	ADMITTED?: string;
	/** WebSocket upgrades a minute per IP address and hub. */
	CONNECTS?: string;
	/** "true" when the relay is deployed by the owner of the hubs it lists
	 * (deploy.sh sets it). Only such a relay carries remote MCP. */
	SELF_DEPLOYED?: string;
	/** MCP requests a minute per client token. */
	MCP_RATE?: string;
	/** Requests a minute per hub to its OAuth routes, which carry no
	 * token the relay can count by. */
	MCP_OAUTH_RATE?: string;
	/** MCP requests answered at once per hub. */
	MCP_OPEN?: string;
	/** Largest MCP request body in bytes. */
	MCP_BODY?: string;
}

/** Where the Worker passes on what the object needs to know. */
const HOST_HEADER = "Mphant-Relay-Host";
const HUB_HEADER = "Mphant-Relay-Hub";

const CLOSE = {
	tooLarge: 4400,
	unregistered: 4401,
	revoked: 4403,
	replaced: 4409,
	rate: 4429,
	goingAway: 1001,
} as const;

const DATA_LIMIT = 64 * 1024;
const RATE_PERIOD_MS = 10_000;
/** Unregistered hub sockets kept at once; older ones are closed. */
const MAX_PENDING_HUBS = 4;
/** Client tokens counted at once per hub, of both kinds together. A
 * personal hub has a few clients; a flood of made-up tokens is refused past
 * this. */
const MAX_MCP_TOKENS = 64;
/** Requests to the OAuth routes answered at once per hub. A waiting
 * sign-in page is held up to 20 s, and counts while it is. */
const MCP_OAUTH_OPEN = 4;
/** Largest form posted to the token or revocation endpoint. */
const MCP_OAUTH_BODY = 16 * 1024;
/** The request headers MCP needs, passed on to the hub; no others are. */
const MCP_REQUEST_HEADERS = ["authorization", "accept", "content-type", "mcp-protocol-version", "origin"];
/** The response headers the hub may set: MCP's, and OAuth's (a redirect,
 * and what keeps sign-in pages out of frames and caches). */
const MCP_RESPONSE_HEADERS = [
	"content-type",
	"cache-control",
	"www-authenticate",
	"allow",
	"retry-after",
	"location",
	"pragma",
	"content-security-policy",
	"x-frame-options",
	"referrer-policy",
];
/** The OAuth routes beside a hub's MCP URL, as passed on to the hub
 * (`path`), and the method each takes. */
const OAUTH_ROUTES: Record<string, "GET" | "POST"> = {
	"/.well-known/oauth-protected-resource": "GET",
	"/.well-known/oauth-authorization-server": "GET",
	"/authorize": "GET",
	"/authorize/wait": "GET",
	"/token": "POST",
	"/revoke": "POST",
};
/** The sign-in pages, which a browser opens by navigating to them. */
const NAVIGATED: Record<string, true> = { "/authorize": true, "/authorize/wait": true };

/** `oauth`: the hub said it tells OAuth's routes apart (`path`). */
type HubAttachment =
	| { role: "hub"; hub: string; host: string; nonce: string; registered: false }
	| { role: "hub"; hub: string; registered: true; admit: string[]; generation: string; mcp?: boolean; oauth?: boolean };
/** `generation` names the registration the pipe was opened under. */
type DeviceAttachment = { role: "device"; c: number; v: string; generation: string };
type RegisteredHub = Extract<HubAttachment, { registered: true }>;
type Attachment = HubAttachment | DeviceAttachment;

interface Limits {
	pipes: number;
	frame: number;
	rate: number;
	admitted: number;
	connects: number;
	mcpRate: number;
	mcpOauthRate: number;
	mcpOpen: number;
	mcpBody: number;
}

/** An MCP request passed on to the hub, until the hub ends its answer.
 * `oauth`: unauthenticated, counted against the OAuth limits. */
interface McpRequest {
	oauth: boolean;
	head: PromiseWithResolvers<{ status: number; headers: Headers }>;
	started: boolean;
	writer: WritableStreamDefaultWriter<Uint8Array>;
	readable: ReadableStream<Uint8Array>;
}

function limits(env: Env): Limits {
	const number = (value: string | undefined, fallback: number) => {
		const parsed = Number(value);
		return Number.isFinite(parsed) && parsed > 0 ? parsed : fallback;
	};
	return {
		pipes: number(env.PIPES, 8),
		frame: number(env.FRAME, 1 << 20),
		rate: number(env.RATE, 256_000),
		admitted: number(env.ADMITTED, 32),
		connects: number(env.CONNECTS, 30),
		mcpRate: number(env.MCP_RATE, 60),
		mcpOauthRate: number(env.MCP_OAUTH_RATE, 30),
		mcpOpen: number(env.MCP_OPEN, 16),
		mcpBody: number(env.MCP_BODY, 1 << 20),
	};
}

function served(env: Env): Set<string> {
	return new Set((env.HUBS ?? "").split(/[\s,]+/).filter((id) => /^[0-9a-f]{64}$/.test(id)));
}

/** Whether the relay may carry remote MCP: deployed by its hubs' owner. */
function selfDeployed(env: Env): boolean {
	return env.SELF_DEPLOYED === "true";
}

function refuse(status: number, reason: string): Response {
	return new Response(reason + "\n", { status });
}

/** The name hubs sign at registration, as a URL writes its host: in lower
 * case and without the default port, which is how `mphd` stores it too. */
export function relayHost(url: URL, env: Pick<Env, "RELAY_HOST">): string {
	return env.RELAY_HOST ? new URL(`https://${env.RELAY_HOST}`).host : url.host;
}

/** A request to a hub's remote MCP: the hub, and the OAuth route as passed
 * on to the hub (none for `/mcp/<hub id>` itself). The metadata documents'
 * names go before the path, as RFC 9728 and RFC 8414 have it. */
export function mcpRoute(pathname: string): { hub: string; path?: string } | undefined {
	const metadata = pathname.match(
		/^(\/\.well-known\/oauth-(?:protected-resource|authorization-server))\/mcp\/([0-9a-f]{64})$/,
	);
	if (metadata) {
		return { hub: metadata[2], path: metadata[1] };
	}
	const beside = pathname.match(/^\/mcp\/([0-9a-f]{64})(\/authorize|\/authorize\/wait|\/token|\/revoke)?$/);
	return beside ? { hub: beside[1], path: beside[2] } : undefined;
}

export default {
	async fetch(request: Request, env: Env): Promise<Response> {
		const url = new URL(request.url);
		const mcp = mcpRoute(url.pathname);
		if (mcp) {
			const { hub } = mcp;
			if (!selfDeployed(env) || !served(env).has(hub)) {
				return refuse(404, "this relay carries no MCP for that hub");
			}
			const headers = new Headers(request.headers);
			headers.set(HUB_HEADER, hub);
			const object = env.HUB.get(env.HUB.idFromName(hub));
			return object.fetch(new Request(request, { headers }));
		}
		const route = url.pathname.match(/^\/v1\/hub\/([0-9a-f]{64})(\/connect)?$/);
		if (!route) {
			return refuse(404, "not a Miniphant relay endpoint");
		}
		if (request.headers.get("Upgrade")?.toLowerCase() !== "websocket") {
			return refuse(426, "expected a WebSocket upgrade");
		}
		const hub = route[1];
		if (!served(env).has(hub)) {
			return refuse(403, "this relay does not serve that hub");
		}
		const headers = new Headers(request.headers);
		headers.set(HOST_HEADER, relayHost(url, env));
		headers.set(HUB_HEADER, hub);
		const object = env.HUB.get(env.HUB.idFromName(hub));
		return object.fetch(new Request(request, { headers }));
	},
} satisfies ExportedHandler<Env>;

export class HubRelay extends DurableObject<Env> {
	/** Bytes per pipe and direction in the current period. In memory only:
	 * an object that hibernated saw no traffic for 10 s anyway. */
	private rates = new Map<string, { start: number; bytes: number }>();
	/** Upgrades per IP address in the current minute. */
	private connects = new Map<string, { start: number; count: number }>();
	/** MCP requests per client token (its SHA-256) in the current minute.
	 * In memory only, like `rates`. */
	private mcpRates = new Map<string, { start: number; count: number }>();
	/** Unauthenticated requests (the OAuth routes) in the current minute. */
	private oauthRate = { start: 0, count: 0 };
	/** MCP requests passed on to the hub and not yet answered in full. */
	private mcpRequests = new Map<number, McpRequest>();

	async fetch(request: Request): Promise<Response> {
		const hub = request.headers.get(HUB_HEADER) ?? "";
		const url = new URL(request.url);
		const mcp = mcpRoute(url.pathname);
		if (mcp) {
			return this.mcp(request, url, mcp.path);
		}
		const ip = request.headers.get("CF-Connecting-IP") ?? "local";
		if (!this.connectAllowed(ip)) {
			return refuse(429, "too many connection attempts");
		}
		if (new URL(request.url).pathname.endsWith("/connect")) {
			return this.connectDevice(request);
		}
		return this.acceptHub(hub, request.headers.get(HOST_HEADER) ?? "");
	}

	private get limits(): Limits {
		return limits(this.env);
	}

	private connectAllowed(ip: string): boolean {
		const now = Date.now();
		const seen = this.connects.get(ip);
		if (!seen || now - seen.start >= 60_000) {
			this.connects.set(ip, { start: now, count: 1 });
			return true;
		}
		seen.count += 1;
		return seen.count <= this.limits.connects;
	}

	/** A request to the hub's MCP endpoint, or to an OAuth route (`path`)
	 * beside it: passed on to the hub over its socket, if the hub turned
	 * MCP on (and, for OAuth, said it serves it), within the limits. */
	private async mcp(request: Request, url: URL, path: string | undefined): Promise<Response> {
		const hub = this.mcpHub();
		if (!hub) {
			return this.registeredHub() ? refuse(403, "MCP is off for this hub") : refuse(503, "the hub is not connected");
		}
		const oauthHub = (attachment(hub) as RegisteredHub).oauth === true;
		if (path !== undefined && !oauthHub) {
			return refuse(404, "this hub serves no OAuth through the relay");
		}
		const method = path === undefined ? "POST" : OAUTH_ROUTES[path];
		if (request.method !== method) {
			return new Response("method not allowed\n", { status: 405, headers: { Allow: method } });
		}
		// Only a browser opening a sign-in page has an Origin to show; a
		// script on a web page has no business anywhere here.
		if (request.headers.has("Origin") && !(path && NAVIGATED[path])) {
			return refuse(403, "not for web pages");
		}
		const authorization = request.headers.get("Authorization");
		// What goes to the hub as `authorization`: a client token on `/mcp`,
		// client credentials at the token and revocation endpoints, nothing
		// on the pages and documents.
		let credential: string | undefined;
		// Counted against the OAuth limits rather than a token's.
		let unauthenticated = path !== undefined;
		let maxBody = MCP_OAUTH_BODY;
		if (path === undefined) {
			maxBody = this.limits.mcpBody;
			// The token is the hub's to judge; one that cannot be a token
			// is not worth passing on.
			const token = authorization?.match(/^Bearer (mph(?:mcp|at)_[0-9a-f]{64})$/)?.[1];
			if (token) {
				credential = authorization!;
				if (!this.mcpAllowed(hex(await sha256(new TextEncoder().encode(token))))) {
					return new Response("too many requests with this token\n", { status: 429, headers: { "Retry-After": "60" } });
				}
			} else if (authorization === null && oauthHub) {
				// A client's first request, to learn where to sign in: the
				// hub answers 401 naming its metadata, if it serves OAuth.
				// Nothing else is needed for that, the body included.
				unauthenticated = true;
				maxBody = 0;
			} else {
				return new Response("a client token is needed\n", {
					status: 401,
					headers: { "WWW-Authenticate": 'Bearer realm="miniphant"' },
				});
			}
		} else if (method === "POST") {
			if (authorization !== null) {
				if (!authorization.startsWith("Basic ")) {
					return refuse(400, "client authentication is Basic or none");
				}
				credential = authorization;
			}
			if (!request.headers.get("Content-Type")?.startsWith("application/x-www-form-urlencoded")) {
				return refuse(415, "a form is expected");
			}
		} else {
			maxBody = 0;
		}
		if (unauthenticated) {
			let open = 0;
			for (const pending of this.mcpRequests.values()) {
				open += pending.oauth ? 1 : 0;
			}
			if (open >= MCP_OAUTH_OPEN) {
				return new Response("too many sign-in requests at once\n", { status: 429, headers: { "Retry-After": "5" } });
			}
			if (!this.oauthAllowed()) {
				return new Response("too many sign-in requests\n", { status: 429, headers: { "Retry-After": "60" } });
			}
		}
		if (this.mcpRequests.size >= this.limits.mcpOpen) {
			return new Response("too many MCP requests at once\n", { status: 429, headers: { "Retry-After": "5" } });
		}
		let body = "";
		// A first request without a token goes on without its body; a GET
		// has none to give.
		if (method === "POST" && (maxBody > 0 || !unauthenticated)) {
			if (Number(request.headers.get("Content-Length") ?? 0) > maxBody) {
				return refuse(413, "the request is too large");
			}
			const bytes = await request.arrayBuffer();
			if (bytes.byteLength > maxBody) {
				return refuse(413, "the request is too large");
			}
			try {
				body = new TextDecoder("utf-8", { fatal: true, ignoreBOM: false }).decode(bytes);
			} catch {
				return refuse(400, "the request is not UTF-8");
			}
		} else if (method === "GET" && (Number(request.headers.get("Content-Length") ?? 0) > 0 || request.body !== null)) {
			if ((await request.arrayBuffer()).byteLength > 0) {
				return refuse(400, "a GET has no body");
			}
		}
		const headers: Record<string, string> = {};
		for (const name of MCP_REQUEST_HEADERS) {
			const value = name === "authorization" ? credential : request.headers.get(name);
			if (value !== null && value !== undefined) {
				headers[name] = value;
			}
		}
		const query = path && NAVIGATED[path] && url.search.length > 1 ? url.search.slice(1) : undefined;
		// Looked up again: the hub may have gone, or turned MCP off, while
		// the body came in.
		const still = this.mcpHub();
		if (!still || (path !== undefined && (attachment(still) as RegisteredHub).oauth !== true)) {
			return refuse(503, "the hub is not connected, or turned MCP off");
		}
		let r = 0;
		while (r === 0 || this.mcpRequests.has(r)) {
			r = new DataView(crypto.getRandomValues(new Uint8Array(4)).buffer).getUint32(0);
		}
		const { readable, writable } = new TransformStream<Uint8Array, Uint8Array>();
		const pending: McpRequest = {
			oauth: unauthenticated,
			head: Promise.withResolvers(),
			started: false,
			writer: writable.getWriter(),
			readable,
		};
		// The client went away: the hub drops the call.
		pending.writer.closed.catch(() => this.cancelMcp(r));
		this.mcpRequests.set(r, pending);
		still.send(JSON.stringify({ t: "mcp_request", r, method: request.method, headers, body, path, query }));
		const head = await pending.head.promise;
		return new Response(pending.readable, head);
	}

	/** The registered hub, if it turned MCP on. */
	private mcpHub(): WebSocket | undefined {
		const hub = this.registeredHub();
		return hub && (attachment(hub) as RegisteredHub).mcp ? hub : undefined;
	}

	/** Counts a request with the token whose digest is `key`. */
	private mcpAllowed(key: string): boolean {
		const now = Date.now();
		const seen = this.mcpRates.get(key);
		if (seen && now - seen.start < 60_000) {
			seen.count += 1;
			return seen.count <= this.limits.mcpRate;
		}
		if (!seen && this.mcpRates.size >= MAX_MCP_TOKENS) {
			for (const [other, counted] of this.mcpRates) {
				if (now - counted.start >= 60_000) {
					this.mcpRates.delete(other);
				}
			}
			if (this.mcpRates.size >= MAX_MCP_TOKENS) {
				return false;
			}
		}
		this.mcpRates.set(key, { start: now, count: 1 });
		return true;
	}

	/** Counts an unauthenticated request against the hub's minute. */
	private oauthAllowed(): boolean {
		const now = Date.now();
		if (now - this.oauthRate.start >= 60_000) {
			this.oauthRate = { start: now, count: 0 };
		}
		this.oauthRate.count += 1;
		return this.oauthRate.count <= this.limits.mcpOauthRate;
	}

	/** The client of request `r` went away; the hub hears of it. */
	private cancelMcp(r: number): void {
		if (this.mcpRequests.delete(r)) {
			this.registeredHub()?.send(JSON.stringify({ t: "mcp_cancel", r }));
		}
	}

	/** The hub's answer to an MCP request, a part at a time. */
	private fromHubMcp(control: { t?: unknown; r?: unknown; status?: unknown; headers?: unknown; data?: unknown }): void {
		const pending = typeof control.r === "number" ? this.mcpRequests.get(control.r) : undefined;
		if (!pending) {
			return;
		}
		if (control.t === "mcp_head" && !pending.started && typeof control.status === "number") {
			const status = control.status >= 200 && control.status <= 599 ? control.status : 502;
			const headers = new Headers();
			const given = (control.headers ?? {}) as Record<string, unknown>;
			for (const name of MCP_RESPONSE_HEADERS) {
				if (typeof given[name] === "string") {
					headers.set(name, given[name]);
				}
			}
			pending.started = true;
			pending.head.resolve({ status, headers });
		} else if (control.t === "mcp_data" && pending.started && typeof control.data === "string") {
			pending.writer.write(new TextEncoder().encode(control.data)).catch(() => { });
		} else if (control.t === "mcp_end") {
			this.mcpRequests.delete(control.r as number);
			if (!pending.started) {
				pending.head.resolve({ status: 502, headers: new Headers() });
			}
			pending.writer.close().catch(() => { });
		}
	}

	/** Ends every MCP request still waiting on a hub that went away. */
	private endMcp(): void {
		for (const pending of this.mcpRequests.values()) {
			if (pending.started) {
				pending.writer.abort("the hub went away").catch(() => { });
			} else {
				pending.head.resolve({ status: 502, headers: new Headers() });
				pending.writer.close().catch(() => { });
			}
		}
		this.mcpRequests.clear();
	}

	/** A hub wants to register: challenge it. */
	private acceptHub(hub: string, host: string): Response {
		const pending = this.ctx
			.getWebSockets("hub")
			.filter((socket) => !(attachment(socket) as HubAttachment).registered);
		for (const stale of pending.slice(0, Math.max(0, pending.length - MAX_PENDING_HUBS + 1))) {
			close(stale, CLOSE.unregistered, "registration took too long");
		}
		const [client, server] = Object.values(new WebSocketPair());
		this.ctx.acceptWebSocket(server, ["hub"]);
		const nonce = base64(crypto.getRandomValues(new Uint8Array(32)));
		server.serializeAttachment({ role: "hub", hub, host, nonce, registered: false } satisfies HubAttachment);
		server.send(JSON.stringify({ t: "challenge", nonce, v: 1 }));
		return new Response(null, { status: 101, webSocket: client });
	}

	/** The hub socket that registered, if any. */
	private registeredHub(): WebSocket | undefined {
		return this.ctx.getWebSockets("hub").find((socket) => (attachment(socket) as HubAttachment).registered);
	}

	/** The registered hub, if `device` was opened under its registration. */
	private hubOf(device: DeviceAttachment): WebSocket | undefined {
		const hub = this.registeredHub();
		return hub && (attachment(hub) as RegisteredHub).generation === device.generation ? hub : undefined;
	}

	/** A device wants a pipe to the hub. */
	private async connectDevice(request: Request): Promise<Response> {
		const bearer = request.headers.get("Authorization")?.match(/^Bearer ([A-Za-z0-9_-]{43})$/);
		if (!bearer) {
			return refuse(403, "not admitted");
		}
		const verifier = base64(await sha256(base64urlDecode(bearer[1])));
		const hub = this.registeredHub();
		if (!hub) {
			return refuse(503, "the hub is not connected");
		}
		const { admit, generation } = attachment(hub) as RegisteredHub;
		if (!admit.includes(verifier)) {
			return refuse(403, "not admitted");
		}
		if (this.ctx.getWebSockets("device").length >= this.limits.pipes) {
			return refuse(429, "too many devices connected to this hub");
		}
		let c = 0;
		while (c === 0 || this.ctx.getWebSockets(`c:${c}`).length > 0) {
			c = new DataView(crypto.getRandomValues(new Uint8Array(4)).buffer).getUint32(0);
		}
		const [client, server] = Object.values(new WebSocketPair());
		this.ctx.acceptWebSocket(server, ["device", `c:${c}`]);
		server.serializeAttachment({ role: "device", c, v: verifier, generation } satisfies DeviceAttachment);
		// Before the 101, so the hub hears of the pipe before its first frame.
		hub.send(JSON.stringify({ t: "open", c }));
		return new Response(null, { status: 101, webSocket: client });
	}

	async webSocketMessage(socket: WebSocket, message: string | ArrayBuffer): Promise<void> {
		const size = typeof message === "string" ? message.length : message.byteLength;
		const seen = attachment(socket);
		if (size > this.limits.frame) {
			if (seen.role === "device") {
				this.endPipe(socket, CLOSE.tooLarge, "message too large", true);
			} else {
				close(socket, CLOSE.tooLarge, "message too large");
			}
			return;
		}
		if (seen.role === "device") {
			return this.fromDevice(socket, seen, message);
		}
		if (!seen.registered) {
			return this.register(socket, seen, message);
		}
		return this.fromHub(socket, message);
	}

	/** A device's frame goes to the hub with its connection id in front. */
	private fromDevice(socket: WebSocket, seen: DeviceAttachment, message: string | ArrayBuffer): void {
		if (typeof message === "string") {
			return;
		}
		const hub = this.hubOf(seen);
		if (!hub) {
			this.endPipe(socket, CLOSE.goingAway, "the hub is not connected", false);
			return;
		}
		if (!this.withinRate(`${seen.c}>`, message.byteLength)) {
			this.endPipe(socket, CLOSE.rate, "over the rate limit", true);
			return;
		}
		const frame = new Uint8Array(4 + message.byteLength);
		new DataView(frame.buffer).setUint32(0, seen.c);
		frame.set(new Uint8Array(message), 4);
		hub.send(frame);
	}

	/** Control from the hub, or a frame for one of its devices. */
	private fromHub(socket: WebSocket, message: string | ArrayBuffer): void {
		if (typeof message === "string") {
			let control: { t?: unknown; set?: unknown; c?: unknown; on?: unknown; oauth?: unknown; r?: unknown };
			try {
				control = JSON.parse(message);
			} catch {
				return;
			}
			if (control.t === "mcp" && typeof control.on === "boolean" && selfDeployed(this.env)) {
				const oauth = control.on && control.oauth === true;
				socket.serializeAttachment({ ...(attachment(socket) as RegisteredHub), mcp: control.on, oauth } satisfies HubAttachment);
			} else if (control.t === "mcp_head" || control.t === "mcp_data" || control.t === "mcp_end") {
				this.fromHubMcp(control);
			} else if (control.t === "admit" && Array.isArray(control.set)) {
				const admit = admissionList(control.set, this.limits.admitted);
				socket.serializeAttachment({ ...(attachment(socket) as RegisteredHub), admit } satisfies HubAttachment);
				for (const device of this.ctx.getWebSockets("device")) {
					if (!admit.includes((attachment(device) as DeviceAttachment).v)) {
						this.endPipe(device, CLOSE.revoked, "no longer admitted", true);
					}
				}
			} else if (control.t === "close" && typeof control.c === "number") {
				for (const device of this.ctx.getWebSockets(`c:${control.c}`)) {
					this.endPipe(device, 1000, "closed by the hub", false);
				}
			}
			return;
		}
		if (message.byteLength < 5) {
			return;
		}
		const c = new DataView(message).getUint32(0);
		const [device] = this.ctx.getWebSockets(`c:${c}`);
		if (!device) {
			return;
		}
		if (!this.withinRate(`${c}<`, message.byteLength - 4)) {
			this.endPipe(device, CLOSE.rate, "over the rate limit", true);
			return;
		}
		device.send(message.slice(4));
	}

	/** Checks the hub's answer to the challenge. */
	private async register(
		socket: WebSocket,
		seen: Extract<HubAttachment, { registered: false }>,
		message: string | ArrayBuffer,
	): Promise<void> {
		let register: { t?: unknown; cert?: unknown; sig?: unknown; admit?: unknown };
		try {
			register = typeof message === "string" ? JSON.parse(message) : {};
		} catch {
			register = {};
		}
		const proven =
			register.t === "register" &&
			typeof register.cert === "string" &&
			typeof register.sig === "string" &&
			(await provesHub(seen, register.cert, register.sig));
		if (!proven) {
			close(socket, CLOSE.unregistered, "registration failed");
			return;
		}
		// A hub that lost its network comes back before its old socket is
		// noticed dead. That socket and its pipes go; only a proven
		// registration can do this. (This socket is not registered yet.)
		for (const other of this.ctx.getWebSockets("hub")) {
			if ((attachment(other) as HubAttachment).registered) {
				other.serializeAttachment({ ...seen, registered: false } satisfies HubAttachment);
				close(other, CLOSE.replaced, "a newer registration took over");
				for (const device of this.ctx.getWebSockets("device")) {
					this.endPipe(device, CLOSE.goingAway, "the hub reconnected", false);
				}
				this.endMcp();
			}
		}
		const admit = admissionList(Array.isArray(register.admit) ? register.admit : [], this.limits.admitted);
		const generation = base64(crypto.getRandomValues(new Uint8Array(12)));
		// MCP stays off until the hub says on, at every registration.
		socket.serializeAttachment({ role: "hub", hub: seen.hub, registered: true, admit, generation, mcp: false } satisfies HubAttachment);
		const { pipes, frame, rate } = this.limits;
		// With the period the rate is averaged over, so the hub can pace
		// what it sends and grants to stay under it. `mcp`: this relay may
		// carry the hub's MCP, being its owner's (and listing it in HUBS).
		socket.send(
			JSON.stringify({
				t: "registered",
				limits: { pipes, frame: Math.min(frame, DATA_LIMIT), rate, period_ms: RATE_PERIOD_MS },
				mcp: selfDeployed(this.env),
			}),
		);
	}

	async webSocketClose(socket: WebSocket, code: number, reason: string): Promise<void> {
		this.gone(socket);
		close(socket, code === 1005 || code === 1006 ? 1000 : code, reason);
	}

	async webSocketError(socket: WebSocket): Promise<void> {
		this.gone(socket);
	}

	/** Ends a device's pipe, telling its hub when the hub did not end it. */
	private endPipe(device: WebSocket, code: number, reason: string, tellHub: boolean): void {
		const seen = attachment(device) as DeviceAttachment;
		if (tellHub) {
			this.hubOf(seen)?.send(JSON.stringify({ t: "close", c: seen.c }));
		}
		// Belongs to no registration now, so its own close says nothing more.
		device.serializeAttachment({ ...seen, generation: "" } satisfies DeviceAttachment);
		close(device, code, reason);
	}

	/** A socket ended: its other side hears of it. */
	private gone(socket: WebSocket): void {
		const seen = attachment(socket);
		if (seen.role === "device") {
			this.rates.delete(`${seen.c}>`);
			this.rates.delete(`${seen.c}<`);
			this.hubOf(seen)?.send(JSON.stringify({ t: "close", c: seen.c }));
		} else if (seen.registered) {
			// Only one hub socket is registered at a time.
			// Closing, but still listed for a moment: no longer the hub.
			socket.serializeAttachment({ role: "hub", hub: seen.hub, host: "", nonce: "", registered: false } satisfies HubAttachment);
			for (const device of this.ctx.getWebSockets("device")) {
				this.endPipe(device, CLOSE.goingAway, "the hub went away", false);
			}
			this.endMcp();
		}
	}

	private withinRate(key: string, bytes: number): boolean {
		const now = Date.now();
		const seen = this.rates.get(key);
		if (!seen || now - seen.start >= RATE_PERIOD_MS) {
			this.rates.set(key, { start: now, bytes });
			return bytes <= (this.limits.rate * RATE_PERIOD_MS) / 1000;
		}
		seen.bytes += bytes;
		return seen.bytes <= (this.limits.rate * RATE_PERIOD_MS) / 1000;
	}
}

function attachment(socket: WebSocket): Attachment {
	return socket.deserializeAttachment() as Attachment;
}

function close(socket: WebSocket, code: number, reason: string): void {
	try {
		socket.close(code, reason);
	} catch {
		// Already closed.
	}
}

/** Verifiers, as the hub sent them: base64 of 32 bytes each. */
function admissionList(set: unknown[], limit: number): string[] {
	return set
		.filter((v): v is string => typeof v === "string" && /^[A-Za-z0-9+/]{43}=$/.test(v))
		.slice(0, limit);
}

/**
 * Whether the hub's answer proves it holds the key of the certificate whose
 * SHA-256 is the hub id, for this relay's name and this challenge.
 */
async function provesHub(
	seen: Extract<HubAttachment, { registered: false }>,
	certText: string,
	sigText: string,
): Promise<boolean> {
	try {
		const cert = base64Decode(certText);
		if (hex(await sha256(cert)) !== seen.hub) {
			return false;
		}
		const signed = concat(
			new TextEncoder().encode("mphant-relay-register-v1\0"),
			new TextEncoder().encode(seen.host),
			new Uint8Array([0]),
			hexDecode(seen.hub),
			base64Decode(seen.nonce),
		);
		return await verifyEcdsa(cert, signed, base64Decode(sigText));
	} catch {
		return false;
	}
}

const P256 = [0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];
const P384 = [0x2b, 0x81, 0x04, 0x00, 0x22];

/** ECDSA with the certificate's key: P-256 with SHA-256 or P-384 with
 * SHA-384, the signature as `r || s`. */
export async function verifyEcdsa(cert: Uint8Array, message: Uint8Array, signature: Uint8Array): Promise<boolean> {
	const spki = subjectPublicKeyInfo(cert);
	const curve = contains(spki, P384) ? "P-384" : contains(spki, P256) ? "P-256" : undefined;
	if (!curve || signature.length !== (curve === "P-384" ? 96 : 64)) {
		return false;
	}
	const key = await crypto.subtle.importKey("spki", spki, { name: "ECDSA", namedCurve: curve }, false, ["verify"]);
	const hash = curve === "P-384" ? "SHA-384" : "SHA-256";
	return crypto.subtle.verify({ name: "ECDSA", hash }, key, signature, message);
}

/** One DER element at `at`: where its content starts and ends. */
function element(der: Uint8Array, at: number): { tag: number; start: number; end: number } {
	const tag = der[at];
	let length = der[at + 1];
	let start = at + 2;
	if (length & 0x80) {
		const count = length & 0x7f;
		if (count === 0 || count > 4) {
			throw new Error("unsupported DER length");
		}
		length = 0;
		for (let i = 0; i < count; i++) {
			length = length * 256 + der[start + i];
		}
		start += count;
	}
	const end = start + length;
	if (tag === undefined || end > der.length) {
		throw new Error("truncated DER");
	}
	return { tag, start, end };
}

/** The certificate's SubjectPublicKeyInfo, header included. */
function subjectPublicKeyInfo(cert: Uint8Array): Uint8Array {
	const certificate = element(cert, 0);
	const tbs = element(cert, certificate.start);
	let at = tbs.start;
	// [0] version is optional; then serial, signature, issuer, validity,
	// subject.
	if (cert[at] === 0xa0) {
		at = element(cert, at).end;
	}
	for (let i = 0; i < 5; i++) {
		at = element(cert, at).end;
	}
	const spki = element(cert, at);
	if (spki.tag !== 0x30) {
		throw new Error("no public key");
	}
	return cert.slice(at, spki.end);
}

function contains(bytes: Uint8Array, needle: number[]): boolean {
	outer: for (let i = 0; i + needle.length <= bytes.length; i++) {
		for (let j = 0; j < needle.length; j++) {
			if (bytes[i + j] !== needle[j]) {
				continue outer;
			}
		}
		return true;
	}
	return false;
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

async function sha256(bytes: Uint8Array): Promise<Uint8Array> {
	return new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
}

function hex(bytes: Uint8Array): string {
	return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
}

function hexDecode(text: string): Uint8Array {
	return new Uint8Array(text.match(/../g)!.map((pair) => parseInt(pair, 16)));
}

export function base64(bytes: Uint8Array): string {
	return btoa(String.fromCharCode(...bytes));
}

function base64Decode(text: string): Uint8Array {
	return Uint8Array.from(atob(text), (c) => c.charCodeAt(0));
}

function base64urlDecode(text: string): Uint8Array {
	return base64Decode(text.replace(/-/g, "+").replace(/_/g, "/") + "=".repeat((4 - (text.length % 4)) % 4));
}
