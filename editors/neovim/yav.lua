-- Minimal Neovim LSP setup for Yav.rs (`yav lsp` / `yav lsp --tower`).
-- Drop into your Neovim config and call `require("yav").setup()`.

local M = {}

function M.setup(opts)
  opts = opts or {}
  local cmd = opts.tower and { "yav", "lsp", "--tower" } or { "yav", "lsp" }

  vim.filetype.add({
    extension = {
      yav = "yav",
      rsx = "rsx",
    },
  })

  vim.api.nvim_create_autocmd("FileType", {
    pattern = { "yav", "rsx", "rust" },
    callback = function(args)
      local root = vim.fs.root(args.buf, { "package.yavml", "Cargo.toml", ".git" })
      if not root then
        return
      end
      vim.lsp.start({
        name = "yav-lsp",
        cmd = cmd,
        root_dir = root,
      })
    end,
  })
end

return M
