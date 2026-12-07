-- devbox's actions for Rex, in the command palette of every Rex app, the iPhone's too.
-- Installed by devbox into ~/.config/rex/ and loaded from init.lua; yours load after it.

local home = os.getenv("HOME") or ""
local devbox = home .. "/.local/bin/devbox"

local function lines(text)
  local out = {}
  for line in (text or ""):gmatch("[^\n]+") do
    out[#out + 1] = line
  end
  return out
end

-- A new window with one terminal in `dir` that types `input` into its shell, so the shell
-- stays when the program ends.
local function terminal(dir, input)
  return rex.session.new_window{
    layout = rex.layout.block{
      flavor = "com.superlogical.terminal.shell",
      options = { cwd = dir, initial_input = input .. "\n" },
    },
  }
end

-- The repository the owner picks, or nothing and why.
local function pick_repo()
  local listed = rex.exec({ devbox, "sync", "--list" })
  if not listed or not listed.ok then
    return nil, "devbox sync --list failed: " .. ((listed and listed.stderr) or "")
  end
  local repos = lines(listed.stdout)
  if #repos == 0 then
    return nil, "no repositories in ~/code yet: run Sync now"
  end
  return rex.ui.pick{ title = "Repository", items = repos }
end

rex.action{
  name = "devbox_new_agent",
  title = "New agent in repo…",
  category = "devbox",
  description = "Start a coding agent in one of your repositories",
  keywords = { "claude", "codex", "opencode", "agent", "repo" },
  run = function(ctx, args)
    local repo, problem = pick_repo()
    if not repo then
      return problem and { error = problem }
    end
    local agent = rex.ui.pick{ title = "Agent", items = { "claude", "codex", "opencode" } }
    if not agent then
      return
    end
    terminal(home .. "/code/" .. repo, agent)
    return { repo = repo, agent = agent }
  end,
}

-- Claude Code's Remote Control: while it runs, the repository is in the Claude app and on
-- claude.ai/code, and each session started there works in a git worktree of its own.
rex.action{
  name = "devbox_claude_remote",
  title = "Claude app in repo…",
  category = "devbox",
  description = "Open one of your repositories to the Claude app and claude.ai/code",
  keywords = { "claude", "remote", "web", "phone", "repo" },
  run = function(ctx, args)
    local repo, problem = pick_repo()
    if not repo then
      return problem and { error = problem }
    end
    terminal(home .. "/code/" .. repo, "claude remote-control --spawn worktree")
    return { repo = repo }
  end,
}

rex.action{
  name = "devbox_sync",
  title = "Sync now",
  category = "devbox",
  description = "Bring every repository up to date without losing local work",
  keywords = { "git", "pull", "repos" },
  run = function(ctx, args)
    terminal(home, devbox .. " sync")
  end,
}

rex.action{
  name = "devbox_status",
  title = "Devbox status",
  category = "devbox",
  description = "Versions, the last sync and maintenance, and what keeps the VM awake",
  run = function(ctx, args)
    terminal(home, devbox .. " status")
  end,
}
