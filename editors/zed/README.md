# Yav.rs for Zed

Add the Yav Language Server (`yav lsp` or `yav lsp --tower` when compiled with `--features lsp-tower`) to your Zed `settings.json`:

```json
{
  "lsp": {
    "yav": {
      "binary": {
        "path": "yav",
        "arguments": ["lsp"]
      }
    }
  },
  "file_types": {
    "HTML": ["yav", "rsx"]
  }
}
```

Ensure `yav` is installed on your `PATH`:

```bash
cargo install --path crates/yav-cli
```
