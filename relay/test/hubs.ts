// Stand-in hubs for the tests: an ECDSA key and a certificate around it.
// The relay reads only the public key out of a certificate and the SHA-256
// of the whole, so the certificate need not be signed. Made fresh for every
// run, in the configuration (to list the hubs in HUBS) and handed to the
// tests through a binding; nothing here is a secret worth keeping.

export interface TestHub {
	id: string;
	cert: string;
	jwk: JsonWebKey;
}

function tlv(tag: number, content: Uint8Array): Uint8Array {
	const length =
		content.length < 0x80
			? [content.length]
			: content.length < 0x100
				? [0x81, content.length]
				: [0x82, content.length >> 8, content.length & 0xff];
	const out = new Uint8Array(1 + length.length + content.length);
	out.set([tag, ...length]);
	out.set(content, 1 + length.length);
	return out;
}

function join(...parts: Uint8Array[]): Uint8Array {
	const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
	let at = 0;
	for (const part of parts) {
		out.set(part, at);
		at += part.length;
	}
	return out;
}

/** A certificate-shaped DER around `spki`. */
export function certificate(spki: Uint8Array): Uint8Array {
	const sequence = (...parts: Uint8Array[]) => tlv(0x30, join(...parts));
	// ecdsa-with-SHA256
	const algorithm = sequence(tlv(0x06, new Uint8Array([0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02])));
	const tbs = sequence(
		tlv(0xa0, tlv(0x02, new Uint8Array([2]))),
		tlv(0x02, new Uint8Array([1])),
		algorithm,
		sequence(),
		sequence(),
		sequence(),
		spki,
	);
	return sequence(tbs, algorithm, tlv(0x03, new Uint8Array([0])));
}

export function base64(bytes: Uint8Array): string {
	return btoa(String.fromCharCode(...bytes));
}

export async function makeHub(curve: "P-256" | "P-384"): Promise<TestHub> {
	const keys = (await crypto.subtle.generateKey({ name: "ECDSA", namedCurve: curve }, true, [
		"sign",
		"verify",
	])) as CryptoKeyPair;
	const spki = new Uint8Array((await crypto.subtle.exportKey("spki", keys.publicKey)) as ArrayBuffer);
	const cert = certificate(spki);
	const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", cert));
	return {
		id: Array.from(digest, (b) => b.toString(16).padStart(2, "0")).join(""),
		cert: base64(cert),
		jwk: (await crypto.subtle.exportKey("jwk", keys.privateKey)) as JsonWebKey,
	};
}
