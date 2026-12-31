// Downloads the bundled FFmpeg binary used to convert HEVC videos to H.264.
// Runs automatically before `npm run build` (npm `prebuild`) when the file is
// missing. Source: https://www.gyan.dev/ffmpeg/builds/ (GPLv3 build).
// The binary is larger than GitHub's 100 MB file limit, so it is not in git.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const binariesDir = join(root, "crates", "wallpaper-ui", "binaries");
const target = join(binariesDir, "ffmpeg.exe");

const URL = "https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip";
const SHA256 = "b9bbbb3acece000cbeec994f856649354e52c773807841e78908374b24d658fd";

if (existsSync(target)) {
  process.exit(0);
}

console.log("FFmpeg is missing. Downloading it (about 120 MB, one time)...");
const res = await fetch(URL);
if (!res.ok) {
  throw new Error(`FFmpeg download failed: HTTP ${res.status}`);
}
const zip = Buffer.from(await res.arrayBuffer());
const actual = createHash("sha256").update(zip).digest("hex");
if (actual !== SHA256) {
  throw new Error(`FFmpeg archive checksum mismatch: ${actual}`);
}

mkdirSync(binariesDir, { recursive: true });
const tmpZip = join(binariesDir, "ffmpeg-download.zip");
writeFileSync(tmpZip, zip);
// Windows 10+ includes bsdtar, which can extract zip archives.
execFileSync("tar.exe", ["-xf", tmpZip, "-C", binariesDir], { stdio: "inherit" });
rmSync(tmpZip, { force: true });

const extracted = readdirSync(binariesDir).find((name) => name.startsWith("ffmpeg-") && !name.endsWith(".zip"));
if (!extracted) {
  throw new Error("FFmpeg archive had an unexpected layout");
}
const folder = join(binariesDir, extracted);
copyFileSync(join(folder, "bin", "ffmpeg.exe"), target);
copyFileSync(join(folder, "LICENSE"), join(binariesDir, "FFMPEG-LICENSE.txt"));
rmSync(folder, { recursive: true, force: true });
console.log(`FFmpeg saved to ${target}`);
