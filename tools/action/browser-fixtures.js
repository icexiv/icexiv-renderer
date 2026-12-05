// Local acceptance assets produced by the Native model, actor and action exporters.
const root = new URL(new URLSearchParams(location.search).get("fixtures") ?? "./", location.href);
export const viewport = document.querySelector("icexiv-viewport");

export async function file(name, signal) {
  const response = await fetch(new URL(name, root), {signal});
  if (response.status === 404) throw new DOMException(name, "NotFoundError");
  if (!response.ok) throw Error(`Failed to read ${name} (${response.status})`);
  return response;
}

export async function manifest(name) {
  return (await file(name)).json();
}

export function sourceFor(manifests, looseFiles = {}) {
  const files = Object.assign({}, ...manifests.map(m => m.files));
  return {
    async read(path, {signal}) {
      if (Object.hasOwn(looseFiles, path)) {
        return new Uint8Array(await (await file(looseFiles[path], signal)).arrayBuffer());
      }
      const hash = files[path];
      if (!hash) throw new DOMException(path, "NotFoundError");
      const bytes = new Uint8Array(await (await file(`objects/${hash.slice(0, 2)}/${hash.slice(2)}`, signal)).arrayBuffer());
      const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
      if (Array.from(digest, n => n.toString(16).padStart(2, "0")).join("") !== hash) {
        throw Error(`Fixture hash mismatch for ${path}`);
      }
      return bytes;
    },
  };
}

export function character(actor) {
  const {files, ...asset} = actor;
  return {id: "actor", asset: {kind: "actor", ...asset}};
}

export function weapon(owner) {
  return {id: "main", asset: {kind: "weapon", modelMain: owner.main, model: owner.owner, resident: owner.mounts.length > 0}};
}

export const grip = {parent: "actor", child: "main", anchor: "n_buki_r"};

export function assert(condition, message) {
  if (!condition) throw Error(message);
}

export function run(test) {
  const output = document.querySelector("output");
  window.ready = test().then(() => { output.textContent = "Passed"; }, error => {
    output.textContent = `Failed: ${error.stack ?? error}`;
    throw error;
  });
}
