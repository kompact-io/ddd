import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const validRef = /^(?:[0-9a-f]{40}|[0-9a-f]{64})(?:-dirty)?$/;

// Nix supplies a revision without needing to copy .git into the source.
// For a direct Vite build, only consult this repo, not an enclosing checkout.
export function gitRef(explicit, root = fileURLToPath(new URL("..", import.meta.url))) {
  if (explicit !== undefined) {
    const ref = explicit.trim();
    return validRef.test(ref) ? ref : "unknown";
  }
  if (!existsSync(join(root, ".git"))) return "unknown";
  try {
    const git = (...args) => execFileSync("git", args, {
      cwd: root, encoding: "utf8", stdio: ["ignore", "pipe", "ignore"],
    }).trim();
    const commit = git("rev-parse", "--verify", "HEAD");
    if (!validRef.test(commit)) return "unknown";
    return git("status", "--porcelain") ? `${commit}-dirty` : commit;
  } catch {
    return "unknown";
  }
}
