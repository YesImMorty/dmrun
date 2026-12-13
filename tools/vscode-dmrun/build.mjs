#!/usr/bin/env node
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, "..", "..");

function findEsbuild() {
  const candidates = [
    path.join(repoRoot, "client", "node_modules", ".bin", "esbuild"),
    path.join(repoRoot, "client", "node_modules", ".bin", "esbuild.cmd"),
    "esbuild"
  ];
  for (const candidate of candidates) {
    if (candidate === "esbuild" || fs.existsSync(candidate)) {
      return candidate;
    }
  }
  throw new Error(
    "esbuild not found. Checked ../../client/node_modules/.bin/esbuild and PATH."
  );
}

const esbuild = findEsbuild();
const outDir = path.join(__dirname, "dist");
fs.mkdirSync(outDir, { recursive: true });

const outfile = path.join(outDir, "extension.js");
const args = [
  path.join(__dirname, "src", "extension.ts"),
  "--bundle",
  "--platform=node",
  "--format=cjs",
  "--target=node18",
  "--external:vscode",
  "--sourcemap",
  "--minify-whitespace",
  "--minify-syntax",
  `--outfile=${outfile}`
];

execFileSync(esbuild, args, { stdio: "inherit", cwd: __dirname });

const stat = fs.statSync(outfile);
console.log(
  `Built ${path.relative(repoRoot, outfile)} (${(stat.size / 1024).toFixed(1)} KiB)`
);
