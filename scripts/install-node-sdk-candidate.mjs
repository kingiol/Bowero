import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { readFile, readdir } from "node:fs/promises";
import { createServer } from "node:http";
import { join } from "node:path";

const directory = process.argv[2];
const files = (await readdir(directory)).filter((file) => file.endsWith(".tgz"));
const packages = new Map();
for (const file of files) {
  const archive = await readFile(join(directory, file));
  const { name, version, ...metadata } = JSON.parse(await new Promise((resolve, reject) => {
    const tar = spawn("tar", ["-xOzf", join(directory, file), "package/package.json"]);
    let output = "";
    tar.stdout.setEncoding("utf8").on("data", (data) => { output += data; });
    tar.on("error", reject);
    tar.on("close", (code) => code === 0 ? resolve(output) : reject(new Error(`Could not read ${file}`)));
  }));
  packages.set(name, { file, archive, name, version, metadata });
}

const sdk = packages.get("@bowero/sdk");
if (!sdk) throw new Error("No @bowero/sdk candidate tarball");

const server = createServer((request, response) => {
  const route = decodeURIComponent(new URL(request.url, "http://localhost").pathname).slice(1);
  const pkg = packages.get(route);
  const artifact = [...packages.values()].find(({ file }) => route === file);
  if (pkg) {
    const { name, version, file, archive, metadata } = pkg;
    const dist = {
      tarball: `http://127.0.0.1:${server.address().port}/${file}`,
      integrity: `sha512-${createHash("sha512").update(archive).digest("base64")}`,
    };
    response.writeHead(200, { "Content-Type": "application/json" });
    response.end(JSON.stringify({ name, "dist-tags": { latest: version }, versions: {
      [version]: { name, version, ...metadata, dist },
    } }));
  } else if (artifact) {
    response.end(artifact.archive);
  } else {
    response.writeHead(404).end();
  }
});

await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
try {
  const registry = `http://127.0.0.1:${server.address().port}`;
  await new Promise((resolve, reject) => {
    const npm = spawn("npm", [
      "install", `@bowero/sdk@${sdk.version}`, "--registry", registry,
      "--cache", join(directory, "npm-cache"), "--no-audit", "--no-fund", "--ignore-scripts",
    ], {
      cwd: directory,
      env: { ...process.env, "npm_config_@bowero:registry": registry },
      stdio: "inherit",
    });
    npm.on("error", reject);
    npm.on("exit", (code) => code === 0 ? resolve() : reject(new Error("SDK install failed")));
  });
} finally {
  server.close();
}
