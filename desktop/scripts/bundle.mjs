// Bundles the signaling server (TypeScript + ws) into one file the app runs with Electron's Node,
// and makes sure the web client is built.
import { build } from "esbuild";
import { existsSync } from "node:fs";
import { execSync } from "node:child_process";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, "..", "..");

await build({
  entryPoints: [join(root, "server", "src", "index.ts")],
  bundle: true,
  platform: "node",
  format: "esm",
  target: "node22",
  outfile: join(here, "..", "build", "server.mjs"),
  external: ["bufferutil", "utf-8-validate"],
  // ws is CommonJS; give the ESM bundle a real `require`.
  banner: { js: "import { createRequire as __cr } from 'node:module'; const require = __cr(import.meta.url);" },
  logLevel: "warning",
});

if (!existsSync(join(root, "web", "dist", "index.html"))) {
  execSync("npx vite build", { cwd: join(root, "web"), stdio: "inherit" });
}
console.log("bundled server -> desktop/build/server.mjs");
