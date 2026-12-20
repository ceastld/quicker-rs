import { readFileSync, mkdirSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { execFileSync } from "node:child_process";
import { join } from "node:path";

process.chdir(fileURLToPath(new URL("../", import.meta.url)));
if (!process.argv.includes("--reuse-wasm")) {
  execFileSync(
    "cargo",
    ["build", "--release", "--locked", "-p", "quicker-studio", "--target", "wasm32-unknown-unknown"],
    { stdio: "inherit" },
  );
}
const read = (name) => readFileSync(name, "utf8");
const wasm = readFileSync("target/wasm32-unknown-unknown/release/quicker_studio.wasm");
const script = ["catalog", "modules", "document", "designer", "scopes", "runner", "app"]
  .map((name) => read("ui/" + name + ".js"))
  .join("\n");
const data = {
  styles: read("ui/studio.css"),
  logo: encodeURIComponent(read("assets/mark.svg")),
  worker: read("ui/worker.js"),
  script,
  wasm: wasm.toString("base64"),
  sample: read("crates/engine/examples/clean-lines.json"),
};
const html = read("ui/index.html").replace(/\{\{(\w+)\}\}/g, (_, key) => data[key]);
const out = process.env.QK_STUDIO_TEST_DIR || "dist";
mkdirSync(out, { recursive: true });
const target = join(out, "Quicker-Studio.html");
writeFileSync(target, html);
console.log(target);
