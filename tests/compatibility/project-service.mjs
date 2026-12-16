import { fileURLToPath } from "node:url";

// Build once with cargo build --locked --manifest-path service/Cargo.toml.
export const projectService = process.env.EDITOR_PROJECT_SERVICE ?? fileURLToPath(
    new URL("../../service/target/debug/asciidoc-project" + (process.platform === "win32" ? ".exe" : ""), import.meta.url)
);
