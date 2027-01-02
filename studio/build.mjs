import { access, cp, mkdir, readdir, readFile, rm, writeFile } from "node:fs/promises";
import { constants } from "node:fs";
import { createHash } from "node:crypto";
import { spawn } from "node:child_process";
import { join, resolve } from "node:path";
import { gzipSync } from "node:zlib";
import { fileURLToPath } from "node:url";

const cliArgs = process.argv.slice(2);
let outArg;
for (let i = 0; i < cliArgs.length; i++) {
  if (cliArgs[i] === "--out" && cliArgs[i + 1]) {
    outArg = cliArgs[++i];
  } else if (cliArgs[i].startsWith("--out=")) {
    outArg = cliArgs[i].slice("--out=".length);
  } else if (!cliArgs[i].startsWith("-") && !outArg) {
    outArg = cliArgs[i];
  }
}
const outDir = outArg ? resolve(outArg) : "dist";

process.chdir(fileURLToPath(new URL(".", import.meta.url)));
let binary = "../client/node_modules/.bin/esbuild";
try {
  await access(binary, constants.X_OK);
} catch {
  binary = "esbuild";
}
await mkdir(outDir, { recursive: true });

function bundle(entry, out, flags) {
  return new Promise((resolvePromise, rejectPromise) => {
    const child = spawn(
      binary,
      [
        entry,
        "--bundle",
        "--minify",
        "--charset=utf8",
        ...flags,
        `--outfile=${join(outDir, out)}`,
      ],
      { stdio: "inherit" },
    );
    child.on("error", rejectPromise);
    child.on("close", (code, signal) => {
      if (code === 0) resolvePromise();
      else rejectPromise(new Error(`esbuild ${entry} failed (${signal ?? code})`));
    });
  });
}

async function shortHash(path) {
  const bytes = await readFile(path);
  return createHash("sha256").update(bytes).digest("hex").slice(0, 10);
}

async function buildAndHash(entry, out, flags) {
  await bundle(entry, out, flags);
  return shortHash(join(outDir, out));
}

// Build bottom-up so each loader embeds the deterministic content hash of its child bundle,
// running independent bundles and asset copies concurrently.
const worldPromise = buildAndHash("src/world/editor.ts", "world.js", [
  "--format=iife",
  "--target=es2022",
  "--loader:.css=text",
]);
const spritesPromise = buildAndHash("src/sprites/page.ts", "sprites.js", [
  "--format=iife",
  "--target=es2022",
  "--loader:.css=text",
]);
const deskCssPromise = buildAndHash("src/desk/desk.css", "desk.css", [
  "--target=chrome100,safari15,firefox100",
]);
const cssPromise = buildAndHash("src/styles.css", "app.css", ["--external:./assets/*"]);
const assetsPromise = (async () => {
  await rm(join(outDir, "assets"), { recursive: true, force: true });
  await cp("assets", join(outDir, "assets"), { recursive: true });
  return shortHash(join(outDir, "assets/dmrun-studio-mark.svg"));
})();

const toolsPromise = Promise.all([worldPromise, spritesPromise]).then(([worldHash, spritesHash]) =>
  buildAndHash("src/tools.ts", "tools.js", [
    "--format=iife",
    "--target=es2022",
    "--loader:.css=text",
    `--define:__SPRITES_ASSET_VER__=${JSON.stringify(spritesHash)}`,
    `--define:__WORLD_ASSET_VER__=${JSON.stringify(worldHash)}`,
  ]),
);
const deskPromise = deskCssPromise.then((deskCssHash) =>
  buildAndHash("src/desk/desk.ts", "desk.js", [
    "--format=iife",
    "--target=es2022",
    `--define:__DESK_CSS_VER__=${JSON.stringify(deskCssHash)}`,
  ]),
);

const [toolsHash, deskHash, deskCssHash, cssHash, markHash, rawHtml] = await Promise.all([
  toolsPromise,
  deskPromise,
  deskCssPromise,
  cssPromise,
  assetsPromise,
  readFile("index.html", "utf8"),
]);

const appHash = await buildAndHash("src/main.ts", "app.js", [
  "--format=iife",
  "--target=es2022",
  `--define:__TOOLS_ASSET_VER__=${JSON.stringify(toolsHash)}`,
  `--define:__DESK_ASSET_VER__=${JSON.stringify(deskHash)}`,
]);

const stampedHtml = rawHtml
  .replace('href="./assets/dmrun-studio-mark.svg"', `href="./assets/dmrun-studio-mark.svg?v=${markHash}"`)
  .replace('href="./app.css"', `href="./app.css?v=${cssHash}"`)
  .replace('href="./desk.css"', `href="./desk.css?v=${deskCssHash}"`)
  .replace('src="./app.js"', `src="./app.js?v=${appHash}"`);
await writeFile(join(outDir, "index.html"), stampedHtml, "utf8");
console.log("Artifact                             Raw bytes   Gzip bytes");
for (
  const path of (await readdir(outDir, { recursive: true, withFileTypes: true })).filter((x) =>
    x.isFile()
  ).map((x) => join(x.parentPath, x.name)).sort()
) {
  const bytes = await readFile(path);
  console.log(
    path.padEnd(38),
    String(bytes.length).padStart(8),
    String(gzipSync(bytes).length).padStart(12),
  );
}
