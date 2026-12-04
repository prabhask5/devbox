-- Your own Rex actions, loaded after devbox's (docs/dotfiles.md).
rex.action{
  name = "open_notes",
  title = "Open notes",
  run = function(ctx, args)
    rex.session.new_window{
      layout = rex.layout.block{
        flavor = "com.superlogical.terminal.shell",
        options = { cwd = os.getenv("HOME") .. "/notes" },
      },
    }
  end,
}
