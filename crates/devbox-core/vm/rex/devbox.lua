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

-- The repository the user picks, or nothing and why.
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
  title = "New agent in a repository…",
  category = "devbox",
  description = "Start a coding agent in one of your repositories",
  keywords = "claude codex opencode agent repo",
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

rex.action{
  name = "devbox_sync",
  title = "Sync now",
  category = "devbox",
  description = "Bring every repository up to date without losing local work",
  keywords = "git pull repos",
  run = function(ctx, args)
    terminal(home, devbox .. " sync")
  end,
}

rex.action{
  name = "devbox_status",
  title = "Devbox status",
  category = "devbox",
  description = "Versions, the last sync and maintenance, and what keeps the devbox awake",
  run = function(ctx, args)
    terminal(home, devbox .. " status")
  end,
}

rex.action{
  name = "devbox_awake",
  title = "What keeps devbox awake…",
  category = "devbox",
  description = "Stop a program that was left running, or keep it without alerts",
  keywords = "awake sleep stop kill process server",
  run = function(ctx, args)
    local listed = rex.exec({ devbox, "awake", "--lines" })
    if not listed or not listed.ok then
      return { error = "devbox awake failed: " .. ((listed and listed.stderr) or "") }
    end
    local ids, items = {}, {}
    for _, line in ipairs(lines(listed.stdout)) do
      local id, label = line:match("^(%S+)\t(.*)$")
      if id then
        -- Two programs can read the same: the number tells them apart.
        label = (#items + 1) .. ". " .. label
        ids[label], items[#items + 1] = id, label
      end
    end
    if #items == 0 then
      return { error = "nothing keeps devbox awake" }
    end
    local program = rex.ui.pick{ title = "Keeping devbox awake", items = items }
    if not program then
      return
    end
    local stop, keep = "Stop it, and what it started", "Keep it, without alerts"
    local choice = rex.ui.pick{ title = program, items = { stop, keep } }
    -- In a window of its own: an action may run for 30 s, and the answer is worth seeing.
    if choice == stop then
      terminal(home, devbox .. " awake stop " .. ids[program])
    elseif choice == keep then
      terminal(home, devbox .. " awake keep " .. ids[program])
    end
  end,
}
