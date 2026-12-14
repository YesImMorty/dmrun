import { access, cp, mkdir, readdir, readFile } from "node:fs/promises";
import { constants } from "node:fs";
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
for (
  const [entry, out, flags] of [
    ["src/main.ts", "app.js", ["--format=iife", "--target=es2022"]],
    ["src/tools.ts", "tools.js", ["--format=iife", "--target=es2022", "--loader:.css=text"]],
    ["src/world/editor.ts", "world.js", ["--format=iife", "--target=es2022", "--loader:.css=text"]],
    ["src/styles.css", "app.css", ["--external:./assets/*"]],
  ]
) {
  execFileSync(binary, [
    entry,
    "--bundle",
    "--minify",
    "--charset=utf8",
    ...flags,
    "--outfile=dist/" + out,
  ], { stdio: "inherit" });
}
await cp("index.html", "dist/index.html");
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
