import { cloudflareTest } from "@cloudflare/vitest-plugin";
import { defineConfig } from "vitest/config";

import { makeHub } from "./test/hubs";

export default defineConfig({
	plugins: [
		cloudflareTest(async () => {
			// Two P-256 hubs like the ones `mphd` makes, one P-384 hub; all
			// listed. Tests make unlisted ones themselves.
			const hubs = [await makeHub("P-256"), await makeHub("P-256"), await makeHub("P-384")];
			return {
				wrangler: { configPath: "./wrangler.jsonc" },
				miniflare: {
					bindings: {
						HUBS: hubs.map((hub) => hub.id).join(","),
						TEST_HUBS: JSON.stringify(hubs),
						PIPES: "3",
						FRAME: "70000",
						RATE: "100000",
						CONNECTS: "20",
						// Tests of a relay not marked so call the Worker with
						// another env.
						SELF_DEPLOYED: "true",
						MCP_RATE: "5",
						// Above the 4 OAuth requests at once, so both limits
						// show.
						MCP_OPEN: "5",
						MCP_OAUTH_RATE: "8",
						MCP_BODY: "1000",
					},
				},
			};
		}),
	],
});
