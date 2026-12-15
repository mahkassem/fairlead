// The Windows install unzips with PowerShell, which reads every argument after
// -Command as command text: a path with a space in it must not reach it there.
// Run with `node --test 'npm/*.test.js'`; `INSTALLER` points it at another copy.
const { test } = require("node:test");
const assert = require("node:assert");
const { spawnSync } = require("node:child_process");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");

const INSTALLER = process.env.INSTALLER || path.join(__dirname, "binary-install.js");
const { expandArchive } = require(INSTALLER);

const ODD = "a user's [folder] $x";

test("the paths go in the environment, not the command", () => {
  const zip = path.join(os.tmpdir(), ODD, "fairlead.zip");
  const dest = path.join(os.tmpdir(), ODD, "out");
  const { file, args, options } = expandArchive(zip, dest);
  assert.strictEqual(file, "powershell.exe");
  assert.strictEqual(args[args.length - 2], "-Command");
  for (const arg of args) {
    assert.ok(!arg.includes(ODD), `a path reached the command line: ${arg}`);
  }
  assert.strictEqual(options.env.FAIRLEAD_ZIP, zip);
  assert.strictEqual(options.env.FAIRLEAD_DEST, dest);
});

/** Every file under `dir`, relative to it, with forward slashes. */
function filesUnder(dir) {
  return fs
    .readdirSync(dir, { recursive: true, withFileTypes: true })
    .filter((e) => e.isFile())
    .map((e) => path.relative(dir, path.join(e.parentPath ?? e.path, e.name)).split(path.sep).join("/"));
}

// The zip is made with Compress-Archive, whose layout for a folder differs between
// releases of PowerShell's Archive module, so the test looks for the file rather
// than at one path: what it proves is that the unzip ran and wrote it under `dest`.
test("PowerShell unzips into a folder with a space", { skip: process.platform !== "win32" }, (t) => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "fairlead unzip "));
  try {
    const src = path.join(root, "release x", "fairlead-x");
    fs.mkdirSync(src, { recursive: true });
    fs.writeFileSync(path.join(src, "fairlead.exe"), "ok");
    const zip = path.join(root, "release x", "fairlead.zip");
    const pack = spawnSync("powershell.exe", [
      "-NoProfile",
      "-NonInteractive",
      "-Command",
      "Compress-Archive -LiteralPath $env:SRC -DestinationPath $env:ZIP",
    ], { env: { ...process.env, SRC: src, ZIP: zip } });
    assert.strictEqual(pack.status, 0, String(pack.stderr));
    const entries = spawnSync("powershell.exe", [
      "-NoProfile",
      "-NonInteractive",
      "-Command",
      "Add-Type -AssemblyName System.IO.Compression.FileSystem; [IO.Compression.ZipFile]::OpenRead($env:ZIP).Entries.FullName",
    ], { env: { ...process.env, ZIP: zip } });
    t.diagnostic(`zip entries: ${String(entries.stdout).trim().split(/\r?\n/).join(", ")}`);

    const dest = path.join(root, "Some User", "node_modules", ".bin_real-x");
    fs.mkdirSync(dest, { recursive: true });
    const { file, args, options } = expandArchive(zip, dest);
    const result = spawnSync(file, args, options);
    t.diagnostic(`expand status ${result.status}; stdout: ${String(result.stdout).trim() || "-"}; stderr: ${String(result.stderr).trim() || "-"}`);
    assert.strictEqual(result.status, 0, String(result.stderr));
    const found = filesUnder(dest);
    t.diagnostic(`unzipped: ${found.join(", ") || "nothing"}`);
    t.diagnostic(`under the temp folder: ${filesUnder(root).join(", ")}`);
    const ps = spawnSync("powershell.exe", [
      "-NoProfile",
      "-NonInteractive",
      "-Command",
      "$PSVersionTable.PSVersion.ToString(); (Get-Command Expand-Archive).Module.Version.ToString(); (Get-Command Expand-Archive).Module.Path",
    ]);
    t.diagnostic(`powershell, archive module: ${String(ps.stdout).trim().split(/\r?\n/).join(" | ")}`);
    const exe = found.filter((f) => path.posix.basename(f) === "fairlead.exe");
    assert.strictEqual(exe.length, 1, `fairlead.exe under ${dest}: ${found.join(", ") || "nothing at all"}`);
    assert.strictEqual(fs.readFileSync(path.join(dest, exe[0]), "utf8"), "ok");
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});
