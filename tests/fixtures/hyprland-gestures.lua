local time, timers, bindings, actions = 0, {}, {}, {}
local keyboard_handlers = {}
local function keyboard(...)
  for _, handler in ipairs(keyboard_handlers) do handler(...) end
end
local window_rules = {}
hl = {
  window_rule = function(rule) window_rules[#window_rules + 1] = rule end,
  dsp = {
    global = function(id) return id end,
    exec_cmd = function(command) return command end,
    submap = function() return "reset" end,
  },
  dispatch = function(action) actions[#actions + 1] = action end,
  bind = function(keys, callback)
    local handle = { removed = false }
    function handle:remove() self.removed = true end
    local previous = bindings[keys]
    bindings[keys] = function()
      if previous then previous() end
      if not handle.removed then callback() end
    end
    return handle
  end,
  on = function(_, callback) keyboard_handlers[#keyboard_handlers + 1] = callback end,
  timer = function(callback, options)
    timers[#timers + 1] = { at = time + options.timeout, callback = callback }
  end,
}
local function advance(target)
  while true do
    local first
    for i, timer in ipairs(timers) do
      if timer.at <= target and (not first or timer.at < timers[first].at) then first = i end
    end
    if not first then break end
    local timer = table.remove(timers, first)
    time = timer.at
    timer.callback()
  end
  time = target
end
local function count(action)
  local total = 0
  for _, dispatched in ipairs(actions) do
    if dispatched == action then total = total + 1 end
  end
  return total
end

local function reload_bindings()
__VERENU_GENERATED_BINDINGS__()
end

-- Hyprland can reload its config without destroying Lua event listeners.
reload_bindings()
reload_bindings()

local function install_window_rules()
__VERENU_GENERATED_WINDOW_RULES__()
end
install_window_rules()
assert(#window_rules == 2, "fresh setup did not install both window policies")
assert(window_rules[1].match.class == "^(com\\.verenu\\.app|[Vv]erenu)$", "window policy depends on executable filename")
assert(window_rules[1].float and window_rules[1].center and window_rules[1].min_size[1] == 1100 and window_rules[1].min_size[2] == 700, "main window size policy missing")
assert(window_rules[2].float and window_rules[2].pin and window_rules[2].no_initial_focus, "pill can tile or steal initial focus")
assert(not window_rules[2].no_focus, "pill buttons cannot receive clicks")

-- With Omarchy's titlebar plugin loaded, only the pill opts out of the bar.
local rules_without_titlebars = #window_rules
hl.plugin = { hyprbars = {} }
install_window_rules()
local bare = window_rules[#window_rules]
assert(#window_rules == rules_without_titlebars * 2 + 1, "titlebar plugin did not add exactly one rule")
assert(bare["hyprbars:no_bar"] == true, "pill keeps a compositor titlebar")
assert(bare.match.title == "^Verenu Dictation Pill$" and bare.match.class == window_rules[2].match.class, "titlebar opt-out does not target the pill")
hl.plugin = nil

keyboard(37, nil, 1)
keyboard(133, nil, 1)
bindings["CTRL + Super_L"]()
advance(312)
keyboard(133, nil, 0)
-- Hyprland can invoke the press binding again while processing the release.
bindings["CTRL + Super_L"]()
advance(475)
keyboard(133, nil, 1)
bindings["CTRL + Super_L"]()
advance(555)
keyboard(133, nil, 0)
bindings["CTRL + Super_L"]()
advance(590)
assert(count("app:dictate") == 1, "double-tap started two captures")
assert(count("handsfree") == 1, "double-tap failed to enter hands-free")
assert(count("app:cancel") == 0, "double-tap dispatched Escape cancellation")
assert(count("app:cancel-chord") == 0, "double-tap rejected its own chord")

-- A second tap's release must not arm another double tap, even when the
-- next press arrives within the double-tap window.
keyboard(133, nil, 1)
bindings["CTRL + Super_L"]()
assert(count("handsfree") == 1, "second release armed a spurious hands-free toggle")
advance(610)
keyboard(133, nil, 0)
keyboard(37, nil, 0)
advance(2000)

advance(2500)
keyboard(133, nil, 1)
bindings["SUPER + Control_L"]()
keyboard(37, nil, 1)
advance(2550)
keyboard(37, nil, 0)
keyboard(133, nil, 0)
advance(2950)
assert(count("release") == 0, "short taps dispatched a hold release")
assert(count("app:dictate-tap-cancel") == 2, "short taps did not cancel exactly once")
assert(count("app:cancel") == 0, "mouse chord cancelled hands-free")

advance(3000)
keyboard(37, nil, 1)
keyboard(133, nil, 1)
bindings["CTRL + Super_L"]()
keyboard(38, nil, 1)
keyboard(39, nil, 1)
assert(count("app:cancel-chord") == 1, "combo rejection did not fire exactly once")
assert(count("app:cancel") == 0, "combo rejection used Escape cancellation")
keyboard(133, nil, 0)
advance(3050)
keyboard(37, nil, 1)
keyboard(133, nil, 1)
bindings["CTRL + Super_L"]()
assert(count("app:dictate") == 4, "combo follow-up started another dictation")
assert(count("handsfree") == 1, "combo follow-up entered hands-free")
advance(4000)

keyboard(37, nil, 1)
keyboard(133, nil, 1)
bindings["CTRL + Super_L"]()
local cancelled_before = count("app:cancel-chord")
local released_before = count("release")
for _, keycode in ipairs({121, 122, 123, 171, 172, 173, 174, 208, 209, 215, 232, 233, 236, 237, 238, 251, 252, 256}) do
  keyboard(keycode, nil, 1)
  keyboard(keycode, nil, 0)
end
assert(count("app:cancel-chord") == cancelled_before, "media control cancelled held dictation")
assert(count("release") == released_before, "media control ended held dictation")
advance(4800)
keyboard(133, nil, 0)
advance(5000)
assert(count("release") == released_before + 1, "modifier release no longer finishes dictation")

keyboard(37, nil, 1)
keyboard(133, nil, 1)
bindings["CTRL + Super_L"]()
cancelled_before = count("app:cancel-chord")
released_before = count("release")
keyboard(191, nil, 1)
advance(6500)
keyboard(191, nil, 2)
assert(count("app:cancel-chord") == cancelled_before, "mouse F13 companion cancelled dictation")
assert(count("release") == released_before, "mouse hold ended before its modifiers were released")
keyboard(191, nil, 0)
keyboard(37, nil, 0)
keyboard(133, nil, 0)
advance(6600)
assert(count("release") == released_before + 1, "mouse release must finish exactly once")

keyboard(37, nil, 1)
keyboard(133, nil, 1)
bindings["CTRL + Super_L"]()
keyboard(38, nil, 1)
assert(count("app:cancel-chord") == cancelled_before + 1, "initial letter shortcut was not rejected")
keyboard(133, nil, 0)
advance(7500)
keyboard(37, nil, 1)
keyboard(133, nil, 1)
bindings["CTRL + Super_L"]()
advance(7560)
keyboard(191, nil, 1)
assert(count("app:cancel-chord") == cancelled_before + 2, "later F13 shortcut was not rejected")
keyboard(133, nil, 0)
advance(8000)

-- Holding the chord must deliver one release when either modifier lifts.
local starts_before = count("app:dictate")
released_before = count("release")
local toggles_before = count("handsfree")
keyboard(37, nil, 1)
keyboard(133, nil, 1)
bindings["CTRL + Super_L"]()
advance(9000)
keyboard(133, nil, 0)
keyboard(37, nil, 0)
advance(9050)
assert(count("app:dictate") == starts_before + 1, "held chord did not start")
assert(count("release") == released_before + 1, "held chord did not release exactly once")
assert(count("handsfree") == toggles_before, "held chord entered hands-free")

released_before = count("release")
keyboard(37, nil, 1)
keyboard(133, nil, 1)
bindings["CTRL + Super_L"]()
advance(10000)
reload_bindings()
keyboard(133, nil, 0)
advance(10050)
assert(count("release") == released_before + 1, "reload during hold failed to release exactly once")

released_before = count("release")
keyboard(37, nil, 1)
keyboard(133, nil, 1)
bindings["CTRL + Super_L"]()
advance(11000)
keyboard(133, nil, 0)
reload_bindings()
advance(11050)
assert(count("release") == released_before + 1, "reload during pending release dispatched twice")

local cancels_before = count("app:dictate-tap-cancel")
starts_before = count("app:dictate")
keyboard(37, nil, 1)
keyboard(133, nil, 1)
bindings["CTRL + Super_L"]()
reload_bindings()
bindings["CTRL + Super_L"]()
assert(count("app:dictate-tap-cancel") == cancels_before, "reload cancelled before the portal press could arrive")
assert(count("app:dictate") == starts_before + 1, "reload accepted a press while retiring the previous chord")
advance(11075)
assert(count("app:dictate-tap-cancel") == cancels_before + 1, "immediate reload did not cancel the short hold")

advance(12000)
toggles_before = count("handsfree")
keyboard(37, nil, 1)
keyboard(133, nil, 1)
bindings["CTRL + Super_L"]()
advance(12080)
keyboard(133, nil, 0)
bindings["CTRL + Super_L"]()
advance(12090)
keyboard(133, nil, 1)
bindings["CTRL + Super_L"]()
advance(12170)
keyboard(133, nil, 0)
bindings["CTRL + Super_L"]()
advance(12210)
assert(count("handsfree") == toggles_before + 1, "a fast second press did not enter hands-free exactly once")
keyboard(37, nil, 0)

advance(13000)
toggles_before = count("handsfree")
keyboard(37, nil, 1)
keyboard(133, nil, 1)
bindings["CTRL + Super_L"]()
advance(13080)
keyboard(133, nil, 0)
bindings["CTRL + Super_L"]()
keyboard(37, nil, 0)
keyboard(37, nil, 1)
advance(13110)
assert(count("handsfree") == toggles_before, "Control alone entered hands-free")
keyboard(37, nil, 0)

advance(14000)
released_before = count("release")
keyboard(37, nil, 1)
keyboard(133, nil, 1)
bindings["CTRL + Super_L"]()
keyboard(38, nil, 1)
keyboard(133, nil, 0)
keyboard(133, nil, 1)
advance(14030)
assert(count("release") == released_before + 1, "rejected combo lost its scheduled release")
keyboard(133, nil, 0)
keyboard(37, nil, 0)

advance(15000)
toggles_before = count("handsfree")
keyboard(37, nil, 1)
reload_bindings()
keyboard(133, nil, 1)
bindings["CTRL + Super_L"]()
advance(15080)
keyboard(133, nil, 0)
bindings["CTRL + Super_L"]()
keyboard(37, nil, 0)
keyboard(133, nil, 1)
advance(15110)
assert(count("handsfree") == toggles_before, "Super alone entered hands-free after reload")
keyboard(133, nil, 0)

advance(16000)
toggles_before = count("handsfree")
keyboard(37, nil, 1)
keyboard(133, nil, 1)
bindings["CTRL + Super_L"]()
advance(16080)
keyboard(133, nil, 0)
bindings["CTRL + Super_L"]()
keyboard(38, nil, 1)
keyboard(133, nil, 1)
advance(16110)
assert(count("handsfree") == toggles_before, "an intervening shortcut entered hands-free")
keyboard(133, nil, 0)
keyboard(37, nil, 0)
advance(16500)
starts_before = count("app:dictate")
keyboard(37, nil, 1)
keyboard(133, nil, 1)
bindings["CTRL + Super_L"]()
assert(count("app:dictate") == starts_before + 1, "intervening shortcut left dictation disabled")
keyboard(133, nil, 0)
keyboard(37, nil, 0)

advance(17000)
toggles_before = count("handsfree")
keyboard(37, nil, 1)
keyboard(133, nil, 1)
bindings["CTRL + Super_L"]()
advance(17080)
keyboard(133, nil, 0)
bindings["CTRL + Super_L"]()
advance(17120)
keyboard(38, nil, 1)
keyboard(133, nil, 1)
bindings["CTRL + Super_L"]()
assert(count("handsfree") == toggles_before, "an intervening key after release entered hands-free")
keyboard(133, nil, 0)
keyboard(37, nil, 0)

-- The compositor classifies physical holds; portal delivery latency must not
-- convert a short tap into a hold or reorder it behind the next chord.
advance(18000)
for _, duration in ipairs({325, 699}) do
  reload_bindings()
  local before = count("app:dictate-tap-cancel")
  local holds = count("release")
  keyboard(37, nil, 1)
  keyboard(133, nil, 1)
  bindings["CTRL + Super_L"]()
  advance(time + duration)
  keyboard(133, nil, 0)
  bindings["CTRL + Super_L"]()
  advance(time + 351)
  assert(count("app:dictate-tap-cancel") == before + 1, "short hold did not cancel as a tap")
  assert(count("release") == holds, "short hold became a long hold")
  keyboard(37, nil, 0)
  advance(time + 500)
end

reload_bindings()
local holds = count("release")
keyboard(37, nil, 1)
keyboard(133, nil, 1)
bindings["CTRL + Super_L"]()
advance(time + 700)
keyboard(133, nil, 0)
bindings["CTRL + Super_L"]()
advance(time + 26)
assert(count("release") == holds + 1, "700ms hold did not release")
local cancels = count("app:cancel-chord")
keyboard(38, nil, 1)
assert(count("app:cancel-chord") == cancels, "a shortcut after a held chord cancelled dictation")
bindings["CTRL + Super_L"]()
keyboard(133, nil, 1)
assert(count("release") == holds + 1, "a fast re-press lost the completed hold")
keyboard(133, nil, 0)
keyboard(37, nil, 0)

advance(time + 500)
reload_bindings()
local before_actions = #actions
keyboard(37, nil, 1)
keyboard(133, nil, 1)
bindings["CTRL + Super_L"]()
advance(time + 80)
keyboard(133, nil, 0)
bindings["CTRL + Super_L"]()
advance(time + 351)
keyboard(133, nil, 1)
bindings["CTRL + Super_L"]()
assert(actions[before_actions + 1] == "app:dictate", "first tap did not start")
assert(actions[before_actions + 2] == "app:dictate-tap-cancel", "expired tap did not cancel before the next press")
assert(actions[before_actions + 4] == "app:dictate", "press after tap window did not start fresh")
keyboard(133, nil, 0)
keyboard(37, nil, 0)

advance(time + 1000)
reload_bindings()
local tap_cancels = count("app:dictate-tap-cancel")
holds = count("release")
keyboard(37, nil, 1)
keyboard(133, nil, 1)
bindings["CTRL + Super_L"]()
advance(time + 80)
keyboard(133, nil, 0)
bindings["CTRL + Super_L"]()
reload_bindings()
advance(time + 30)
assert(count("app:dictate-tap-cancel") == tap_cancels + 1, "reload did not cancel a pending short tap")
assert(count("release") == holds, "reload promoted a short tap to a hold")
keyboard(37, nil, 0)

advance(time + 1000)
reload_bindings()
holds = count("release")
keyboard(37, nil, 1)
keyboard(133, nil, 1)
bindings["CTRL + Super_L"]()
advance(time + 80)
keyboard(133, nil, 0)
bindings["CTRL + Super_L"]()
advance(time + 80)
keyboard(133, nil, 1)
bindings["CTRL + Super_L"]()
reload_bindings()
keyboard(133, nil, 0)
keyboard(37, nil, 0)
advance(time + 400)
assert(count("release") == holds, "reload released a hands-free conversion")

advance(time + 1000)
reload_bindings()
local handsfree_before = count("handsfree")
keyboard(37, nil, 1)
keyboard(133, nil, 1)
bindings["CTRL + Super_L"]()
advance(time + 80)
keyboard(133, nil, 0)
bindings["CTRL + Super_L"]()
keyboard(37, nil, 0)
keyboard(105, nil, 1)
bindings["CTRL + Super_L"]()
keyboard(133, nil, 1)
assert(count("handsfree") == handsfree_before + 1, "switching modifier side lost a double tap")
keyboard(133, nil, 0)
keyboard(105, nil, 0)

advance(time + 1000)
reload_bindings()
keyboard(37, nil, 1)
keyboard(133, nil, 1)
local function rebind_to_space()
__VERENU_ALTERNATE_BINDINGS__()
end
rebind_to_space()
keyboard(133, nil, 0)
keyboard(65, nil, 1)
bindings["CTRL + SPACE"]()
advance(time + 80)
keyboard(65, nil, 0)
bindings["CTRL + SPACE"]()
advance(time + 80)
handsfree_before = count("handsfree")
keyboard(65, nil, 1)
bindings["CTRL + SPACE"]()
assert(count("handsfree") == handsfree_before + 1, "rebinding retained a stale key from the previous chord")
keyboard(65, nil, 0)
keyboard(37, nil, 0)
-- Hyprland runs the bind callback a second time when the trigger key (the one
-- pressed last) lifts, after the key event for that release. Replay every
-- hold-and-release order exactly as the compositor delivers it.
local chords = {
  { bind = "CTRL + Super_L", held = 37, trigger = 133 },
  { bind = "SUPER + Control_L", held = 133, trigger = 37 },
}
for _, chord in ipairs(chords) do
  for _, order in ipairs({ { chord.held, chord.trigger }, { chord.trigger, chord.held } }) do
    advance(time + 1000)
    reload_bindings()
    local starts, ends = count("app:dictate"), count("release")
    keyboard(chord.held, nil, 1)
    keyboard(chord.trigger, nil, 1)
    bindings[chord.bind]()
    advance(time + 2000)
    for _, key in ipairs(order) do
      keyboard(key, nil, 0)
      if key == chord.trigger then bindings[chord.bind]() end
      advance(time + 60)
    end
    advance(time + 1000)
    assert(count("app:dictate") == starts + 1, "releasing a held chord started another dictation")
    assert(count("release") == ends + 1, "held chord did not release exactly once")

    -- The next chord must still work.
    keyboard(chord.held, nil, 1)
    keyboard(chord.trigger, nil, 1)
    bindings[chord.bind]()
    assert(count("app:dictate") == starts + 2, "a finished hold swallowed the next chord")
    keyboard(chord.trigger, nil, 0)
    bindings[chord.bind]()
    keyboard(chord.held, nil, 0)
  end

  -- Hold one key and double-tap the other, with both release follow-ups.
  advance(time + 1000)
  reload_bindings()
  local starts, ends = count("app:dictate"), count("release")
  local toggles, taps = count("handsfree"), count("app:dictate-tap-cancel")
  keyboard(chord.held, nil, 1)
  for _ = 1, 2 do
    keyboard(chord.trigger, nil, 1)
    bindings[chord.bind]()
    advance(time + 90)
    keyboard(chord.trigger, nil, 0)
    bindings[chord.bind]()
    advance(time + 110)
  end
  keyboard(chord.held, nil, 0)
  advance(time + 1000)
  assert(count("app:dictate") == starts + 1, "double-tap started two captures")
  assert(count("handsfree") == toggles + 1, "double-tap toggled hands-free more than once")
  assert(count("release") == ends, "double-tap released the hands-free capture")
  assert(count("app:dictate-tap-cancel") == taps, "double-tap cancelled the capture")
end

-- Some mice can only send Control-Super with F13. All three go down together
-- and lift together. A held F13 can be repeated by a virtual keyboard, either
-- as more presses or as a release before each press.
local function mouse_down()
  keyboard(37, nil, 1)
  keyboard(133, nil, 1)
  bindings["CTRL + Super_L"]()
  keyboard(191, nil, 1)
end
local function mouse_up()
  keyboard(37, nil, 0)
  keyboard(133, nil, 0)
  bindings["CTRL + Super_L"]()
  keyboard(191, nil, 0)
end
local function repeat_f13(release_first)
  advance(time + 250)
  for _ = 1, 20 do
    if release_first then keyboard(191, nil, 0) end
    keyboard(191, nil, 1)
    advance(time + 40)
  end
end

for _, release_first in ipairs({ false, true }) do
  local kind = release_first and "release/press" or "press"
  advance(time + 1000)
  reload_bindings()
  local rejected, ends = count("app:cancel-chord"), count("release")
  mouse_down()
  repeat_f13(release_first)
  assert(count("app:cancel-chord") == rejected, "repeated F13 " .. kind .. " cancelled a mouse hold")
  assert(count("release") == ends, "repeated F13 " .. kind .. " ended a mouse hold")
  mouse_up()
  advance(time + 100)
  assert(count("release") == ends + 1, "mouse hold with repeated F13 did not release exactly once")

  -- Any other key during that hold still cancels.
  advance(time + 1000)
  rejected = count("app:cancel-chord")
  mouse_down()
  repeat_f13(release_first)
  keyboard(38, nil, 1)
  assert(count("app:cancel-chord") == rejected + 1, "a letter during a mouse hold was not rejected")
  mouse_up()

  -- The next press starts without F13, so a later F13 is another shortcut.
  advance(time + 1000)
  rejected = count("app:cancel-chord")
  keyboard(37, nil, 1)
  keyboard(133, nil, 1)
  bindings["CTRL + Super_L"]()
  advance(time + 250)
  if release_first then keyboard(191, nil, 0) end
  keyboard(191, nil, 1)
  assert(count("app:cancel-chord") == rejected + 1, "F13 acceptance carried over to the next press")
  keyboard(191, nil, 0)
  keyboard(37, nil, 0)
  keyboard(133, nil, 0)

  -- A quick tap still cancels once.
  advance(time + 1000)
  local starts, taps = count("app:dictate"), count("app:dictate-tap-cancel")
  rejected, ends = count("app:cancel-chord"), count("release")
  mouse_down()
  advance(time + 80)
  mouse_up()
  advance(time + 500)
  assert(count("app:dictate") == starts + 1, "mouse quick tap did not start")
  assert(count("app:dictate-tap-cancel") == taps + 1, "mouse quick tap did not cancel once")
  assert(count("release") == ends, "mouse quick tap became a hold")
  assert(count("app:cancel-chord") == rejected, "mouse quick tap was rejected")

  -- A double tap enters hands-free, even if the second press is then held.
  advance(time + 1000)
  local toggles = count("handsfree")
  starts, taps = count("app:dictate"), count("app:dictate-tap-cancel")
  mouse_down()
  advance(time + 80)
  mouse_up()
  advance(time + 100)
  mouse_down()
  repeat_f13(release_first)
  mouse_up()
  advance(time + 1000)
  assert(count("app:dictate") == starts + 1, "mouse double tap started two captures")
  assert(count("handsfree") == toggles + 1, "mouse double tap did not enter hands-free once")
  assert(count("app:dictate-tap-cancel") == taps, "mouse double tap cancelled the capture")
  assert(count("release") == ends, "mouse double tap released the hands-free capture")
  assert(count("app:cancel-chord") == rejected, "repeated F13 rejected a mouse double tap")
end

print("Generated Hyprland gesture regressions passed")
