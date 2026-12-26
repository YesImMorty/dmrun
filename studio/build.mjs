import { access, cp, mkdir, readdir, readFile, writeFile } from "node:fs/promises";
import { constants } from "node:fs";
import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { gzipSync } from "node:zlib";
import { fileURLToPath } from "node:url";

process.chdir(fileURLToPath(new URL(".", import.meta.url)));
let binary = "../client/node_modules/.bin/esbuild";
try {
  await access(binary, constants.X_OK);
} catch {
  binary = "esbuild";
}
await mkdir("dist", { recursive: true });

function bundle(entry, out, flags) {
  execFileSync(binary, [
    entry,
    "--bundle",
    "--minify",
    "--charset=utf8",
    ...flags,
    "--outfile=dist/" + out,
  ], { stdio: "inherit" });
}

async function shortHash(path) {
  const bytes = await readFile(path);
  return createHash("sha256").update(bytes).digest("hex").slice(0, 10);
}

// Build bottom-up so each loader embeds the deterministic content hash of its child bundle.
bundle("src/world/editor.ts", "world.js", ["--format=iife", "--target=es2022", "--loader:.css=text"]);
const worldHash = await shortHash("dist/world.js");

bundle("src/sprites/page.ts", "sprites.js", ["--format=iife", "--target=es2022", "--loader:.css=text"]);
const spritesHash = await shortHash("dist/sprites.js");

bundle("src/tools.ts", "tools.js", [
  "--format=iife",
  "--target=es2022",
  "--loader:.css=text",
  `--define:__SPRITES_ASSET_VER__=${JSON.stringify(spritesHash)}`,
  `--define:__WORLD_ASSET_VER__=${JSON.stringify(worldHash)}`,
]);
const toolsHash = await shortHash("dist/tools.js");

bundle("src/desk/desk.css", "desk.css", ["--target=chrome100,safari15,firefox100"]);
const deskCssHash = await shortHash("dist/desk.css");
bundle("src/desk/desk.ts", "desk.js", [
  "--format=iife",
  "--target=es2022",
  `--define:__DESK_CSS_VER__=${JSON.stringify(deskCssHash)}`,
]);
const deskHash = await shortHash("dist/desk.js");

bundle("src/main.ts", "app.js", [
  "--format=iife",
  "--target=es2022",
  `--define:__TOOLS_ASSET_VER__=${JSON.stringify(toolsHash)}`,
  `--define:__DESK_ASSET_VER__=${JSON.stringify(deskHash)}`,
]);
const appHash = await shortHash("dist/app.js");

bundle("src/styles.css", "app.css", ["--external:./assets/*"]);
const cssHash = await shortHash("dist/app.css");

const rawHtml = await readFile("index.html", "utf8");
const stampedHtml = rawHtml
  .replace('href="./app.css"', `href="./app.css?v=${cssHash}"`)
  .replace('src="./app.js"', `src="./app.js?v=${appHash}"`);
await writeFile("dist/index.html", stampedHtml, "utf8");
await cp("assets", "dist/assets", { recursive: true });
console.log("Artifact                             Raw bytes   Gzip bytes");
for (
  const path of (await readdir("dist", { recursive: true, withFileTypes: true })).filter((x) =>
    x.isFile()
  ).map((x) => x.parentPath + "/" + x.name).sort()
) {
  const bytes = await readFile(path);
  console.log(
    path.padEnd(38),
    String(bytes.length).padStart(8),
    String(gzipSync(bytes).length).padStart(12),
  );
}
