// Only ephemeral Ed25519 keys, never serialize the private key.
import fs from "node:fs";
import { signReleaseManifest } from "../../services/cf-hub/src/crypto.ts";
const manifest = JSON.parse(fs.readFileSync(0, "utf8"));
const pair = await crypto.subtle.generateKey({ name: "Ed25519" }, false, ["sign", "verify"]);
manifest.signature = await signReleaseManifest(manifest, pair.privateKey, {
  iss: "http://127.0.0.1",
  kid: "offline-only",
});
const pub = Buffer.from(await crypto.subtle.exportKey("raw", pair.publicKey)).toString("hex");
process.stdout.write(JSON.stringify({ pub, manifest }));
