#!/usr/bin/env node
// End to end: the real `mphd` and `mph` from this repository, through the
// relay running in Cloudflare's local runtime (`wrangler dev`). Nothing is
// deployed and no Cloudflare account is used.
//
//   node test/e2e/run.mjs        from relay/, after `npm install`
//
// Builds the two binaries with cargo (honouring CARGO_TARGET_DIR), or takes
// them from MPH_BIN_DIR. Everything runs under a temporary directory, on
// free loopback ports, and is removed at the end.
//
// The relay is first run exactly as deployed (wrangler.jsonc), then wrapped
// as a hostile operator (test/e2e/hostile.ts) that keeps every byte, flips a
// bit, or hands the device to another hub. The outcomes are those of the
// table in docs/relay.md.

import assert from "node:assert/strict";
import { execFile, execFileSync, spawn } from "node:child_process";
import { createPrivateKey, createHash, sign } from "node:crypto";
import { mkdirSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const relayDir = resolve(import.meta.dirname, "../..");
const repo = resolve(relayDir, "..");
const root = mkdtempSync(join(tmpdir(), "mphant-relay-e2e-"));
const children = [];

function log(text) {
	console.log(`e2e: ${text}`);
}

function binaries() {
	if (process.env.MPH_BIN_DIR) {
		return process.env.MPH_BIN_DIR;
	}
	execFileSync("cargo", ["build", "-p", "mphantd", "-p", "mphant"], { cwd: repo, stdio: "inherit" });
	return join(process.env.CARGO_TARGET_DIR ?? join(repo, "target"), "debug");
}

function freePort() {
	return new Promise((done) => {
		const server = createServer();
		server.listen(0, "127.0.0.1", () => {
			const { port } = server.address();
			server.close(() => done(port));
		});
	});
}

const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

/** A child process whose output is kept and can be waited on. */
function start(name, command, args, env, cwd = root) {
	const child = spawn(command, args, { env, cwd, detached: true, stdio: ["ignore", "pipe", "pipe"] });
	children.push(child);
	child.output = "";
	const take = (chunk) => {
		child.output += chunk.toString();
		if (process.env.E2E_VERBOSE) {
			process.stderr.write(`[${name}] ${chunk}`);
		}
	};
	child.stdout.on("data", take);
	child.stderr.on("data", take);
	child.ended = new Promise((done) => child.on("exit", (code) => done(code)));
	return child;
}

async function until(what, ready, ms = 30_000) {
	const deadline = Date.now() + ms;
	while (!(await ready())) {
		if (Date.now() > deadline) {
			throw new Error(`timed out waiting for ${what}`);
		}
		await sleep(100);
	}
}

function stop(child) {
	if (child.exitCode === null) {
		try {
			process.kill(-child.pid, "SIGTERM");
		} catch {
			// Already gone.
		}
	}
	return child.ended;
}

const bin = binaries();
const fakeHome = join(root, "home");
mkdirSync(fakeHome);
const relayPort = await freePort();
const relayHost = `127.0.0.1:${relayPort}`;

/** One hub: its own home, port and environment. */
async function hub(name) {
	const home = join(root, name);
	const port = await freePort();
	const env = {
		...process.env,
		HOME: fakeHome,
		MPHANT_HOME: home,
		MPHANT_VAULT: "file",
		MPHANT_LISTEN: `127.0.0.1:${port}`,
		HERDR_SOCKET_PATH: join(root, `${name}-herdr.sock`),
	};
	const mphd = (...args) => execFileSync(join(bin, "mphd"), args, { env, encoding: "utf8", stdio: "pipe" });
	mphd("relay", relayHost);
	const id = mphd("relay", "id").trim();
	return {
		name,
		home,
		id,
		mphd,
		process: undefined,
		registrations() {
			return (this.process?.output.match(/registered at relay/g) ?? []).length;
		},
		run() {
			this.process = start(name, join(bin, "mphd"), [], env);
		},
	};
}

/** A device: its own login, running `mph`. */
function device(name) {
	const home = join(root, `device-${name}`);
	const env = { ...process.env, HOME: fakeHome, MPHANT_HOME: home };
	return {
		/** Runs `mph`; asynchronously, so the hubs' and relay's output keeps
		 * being read meanwhile. */
		mph(...args) {
			return new Promise((done) =>
				execFile(join(bin, "mph"), args, { env, encoding: "utf8", timeout: 30_000 }, (error, stdout, stderr) =>
					done({ ok: !error, stdout, stderr }),
				),
			);
		},
		watch() {
			return start(`${name}-watch`, join(bin, "mph"), ["sessions", "--watch"], env);
		},
	};
}

function secretOf(link) {
	return link.match(/mph1\.[0-9a-f]{64}\.([0-9a-f]{64})/)[1];
}

/** What a device of that secret presents to the relay. */
function bearer(secret) {
	const digest = createHash("sha256").update(secret).digest();
	const admit = createHash("sha256").update(Buffer.from("mphant-relay-admit-v1\0")).update(digest).digest();
	return `Bearer ${admit.toString("base64url")}`;
}

let relay;
async function startRelay(config, vars) {
	const args = ["wrangler", "dev", "-c", config, "--ip", "127.0.0.1", "--port", String(relayPort)];
	args.push("--persist-to", join(root, "wrangler-state"), "--show-interactive-dev-session=false");
	for (const [key, value] of Object.entries(vars)) {
		args.push("--var", `${key}:${value}`);
	}
	const env = { ...process.env, HOME: fakeHome, WRANGLER_SEND_METRICS: "false", CI: "1" };
	relay = start("relay", "npx", args, env, relayDir);
	await until("wrangler dev", () => /Ready on/.test(relay.output), 60_000);
}

async function restartRelay(hubs, config, vars) {
	const before = hubs.map((h) => h.registrations());
	await stop(relay);
	await startRelay(config, vars);
	await until("the hubs to register again", () => hubs.every((h, i) => h.registrations() > before[i]), 60_000);
}

async function scan(id, needles) {
	const url = `http://${relayHost}/e2e/scan/${id}?for=${needles.map(encodeURIComponent).join(",")}`;
	return (await fetch(url)).json();
}

/** Opens a hub socket as `hub` and answers the challenge with `answer`. */
async function registerAs(id, answer) {
	const socket = new WebSocket(`ws://${relayHost}/v1/hub/${id}`);
	const closed = new Promise((done) => socket.addEventListener("close", (e) => done(e.code)));
	const challenge = await new Promise((done) => socket.addEventListener("message", (e) => done(JSON.parse(e.data))));
	socket.send(JSON.stringify({ t: "register", v: 1, admit: [], ...answer(Buffer.from(challenge.nonce, "base64")) }));
	return closed;
}

let failed = false;
try {
	const a = await hub("hub-a");
	const b = await hub("hub-b");
	const hubs = [a, b];
	// Many connections from one address in a minute; the limit has its own test.
	const served = { HUBS: `${a.id},${b.id}`, CONNECTS: "1000" };

	// The hubs listen on loopback only, so their links name the relay alone.
	const phoneLink = a.mphd("pair", "phone").trim();
	assert.match(phoneLink, new RegExp(`^mphant:///mph1\\.${a.id}\\.[0-9a-f]{64}\\?relay=${relayHost}$`));
	const tabletLink = b.mphd("pair", "tablet").trim();

	log("the relay as deployed");
	await startRelay("wrangler.jsonc", served);
	a.run();
	b.run();
	await until("both hubs to register", () => a.registrations() > 0 && b.registrations() > 0);
	const phone = device("phone");
	assert.ok((await phone.mph("login", phoneLink)).ok);
	let result = await phone.mph("sessions");
	assert.ok(result.ok, result.stderr);
	assert.match(result.stdout, /testbox|offline|herdr|no sessions/i);
	result = await phone.mph("bots");
	assert.ok(result.ok, result.stderr);
	result = await phone.mph("notify", "Relay", "hello through the relay");
	assert.ok(result.ok, result.stderr);
	assert.match(a.process.output, /phone connected from relay/);
	log("sessions, bots and notify work through the relay");

	// A stranger with a made-up secret is turned away before the hub.
	const stranger = device("stranger");
	const made = phoneLink.replace(/\.[0-9a-f]{64}\?/, `.${"5a".repeat(32)}?`);
	assert.ok((await stranger.mph("login", made)).ok);
	const connectionsBefore = (a.process.output.match(/connected from relay/g) ?? []).length;
	result = await stranger.mph("sessions");
	assert.ok(!result.ok);
	assert.match(result.stderr, /does not admit this device/);
	assert.equal((a.process.output.match(/connected from relay/g) ?? []).length, connectionsBefore);
	assert.ok(!/TLS handshake/.test(a.process.output));
	log("a stranger is refused by the relay; the hub sees no connection");

	// Another key cannot register as hub A, with its own certificate or A's.
	const identity = JSON.parse(readFileSync(join(b.home, "identity.json"), "utf8"));
	const key = createPrivateKey({ key: Buffer.from(identity.private_key, "hex"), format: "der", type: "pkcs8" });
	const answer = (cert) => (nonce) => {
		const signed = Buffer.concat([
			Buffer.from(`mphant-relay-register-v1\0${relayHost}\0`),
			Buffer.from(a.id, "hex"),
			nonce,
		]);
		return { cert, sig: sign("sha256", signed, { key, dsaEncoding: "ieee-p1363" }).toString("base64") };
	};
	const aCert = Buffer.from(JSON.parse(readFileSync(join(a.home, "identity.json"), "utf8")).certificate, "hex");
	assert.equal(await registerAs(a.id, answer(Buffer.from(identity.certificate, "hex").toString("base64"))), 4401);
	assert.equal(await registerAs(a.id, answer(aCert.toString("base64"))), 4401);
	assert.ok((await phone.mph("sessions")).ok, "hub A is still the registered one");
	log("another key registering as the hub is closed with 4401");

	// Revoking ends the open connection and the relay refuses the device.
	const laptopLink = a.mphd("pair", "laptop").trim();
	const laptop = device("laptop");
	await laptop.mph("login", laptopLink);
	await until("the relay to admit the laptop", async () => (await laptop.mph("sessions")).ok);
	const watching = laptop.watch();
	await until("the laptop to watch", () => /laptop connected from relay/.test(a.process.output));
	a.mphd("revoke", "laptop");
	const code = await Promise.race([watching.ended, sleep(10_000).then(() => "running")]);
	assert.notEqual(code, "running", "the revoked device's connection ended");
	result = await laptop.mph("sessions");
	assert.ok(!result.ok);
	assert.match(result.stderr, /does not admit this device|rejected this device/);
	assert.ok((await phone.mph("sessions")).ok);
	log("a revoked device is cut off and refused");

	log("the relay wrapped to watch every byte");
	await restartRelay(hubs, "test/e2e/wrangler.jsonc", { ...served, MODE: "" });
	result = await phone.mph("notify", "Relay", "hello through the relay");
	assert.ok(result.ok, result.stderr);
	const phoneSecret = secretOf(phoneLink);
	let seen = await scan(a.id, ["mphantd", "Bearer", phoneSecret, "hello through the relay"]);
	assert.ok(seen.bytes > 0);
	assert.ok(seen.found.mphantd >= 1, "the server name in the ClientHello");
	assert.equal(seen.found.Bearer, 0);
	assert.equal(seen.found[phoneSecret], 0);
	assert.equal(seen.found["hello through the relay"], 0);
	log(`the relay carried ${seen.bytes} bytes: the server name in clear, never the secret or the content`);

	// Idle long enough for the object to leave memory; the hub's socket and
	// its admission list stay.
	const instance = seen.instance;
	await sleep(14_000);
	result = await phone.mph("sessions");
	assert.ok(result.ok, result.stderr);
	seen = await scan(a.id, []);
	log(
		seen.instance === instance
			? "after 14 s idle the object was still in memory; the device connected"
			: "after 14 s idle the object had left memory; the hub's socket and list were still there",
	);

	log("a relay that flips one bit");
	await restartRelay(hubs, "test/e2e/wrangler.jsonc", { ...served, MODE: "flip" });
	result = await phone.mph("notify", "Relay", "changed?");
	assert.ok(!result.ok, "the command must not be reported done");
	assert.match(result.stderr, /decrypt/);
	assert.ok((await scan(a.id, [])).flipped);
	log(`mph: ${result.stderr.trim()}`);

	log("a relay that hands the device to another hub");
	await restartRelay(hubs, "test/e2e/wrangler.jsonc", {
		...served,
		MODE: "crosswire",
		CROSS_TO: b.id,
		CROSS_BEARER: bearer(secretOf(tabletLink)),
	});
	result = await phone.mph("sessions");
	assert.ok(!result.ok);
	assert.match(result.stderr, /through the relay/);
	assert.match(result.stderr, /certificate/i);
	assert.doesNotMatch(result.stderr, /pair again/);
	seen = await scan(b.id, ["Bearer", phoneSecret]);
	assert.ok(seen.bytes > 0, "the device's bytes reached the other hub");
	assert.equal(seen.found[phoneSecret], 0);
	assert.equal(seen.found.Bearer, 0);
	assert.ok(!/phone connected/.test(b.process.output));
	log(`mph: ${result.stderr.trim()}`);
	log("all cases behaved as designed");
} catch (e) {
	failed = true;
	console.error(e);
	for (const child of children) {
		console.error(`--- ${child.spawnargs.slice(0, 3).join(" ")}\n${child.output.slice(-3000)}`);
	}
} finally {
	await Promise.all(children.map(stop));
	rmSync(root, { recursive: true, force: true });
}
process.exit(failed ? 1 : 0);
