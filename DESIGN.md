# Verenu UI Design System

This is the source of truth for shared frontend controls. Use it before adding or changing a button, dropdown, toggle, or control animation.

## Source of truth

| File | Owns |
| --- | --- |
| [`src/theme.css`](src/theme.css) | Themeable color, typography, radius, layout, and base elevation tokens. |
| [`src/ui.css`](src/ui.css) | Shared button states, dropdown anatomy, focus feedback, and CSS motion tokens. |
| [`src/lib/motion.ts`](src/lib/motion.ts) | Svelte transition timing, distance, reduced-motion behavior, and reusable transition helpers. |
| [`src/lib/components/Dropdown.svelte`](src/lib/components/Dropdown.svelte) | Headless outside-click and Escape handling for composed dropdowns. |
| [`src/lib/components/Toggle.svelte`](src/lib/components/Toggle.svelte) | The shared accessible switch control. The `toggle` class is a smoke-test contract. |
| [`src/lib/components/Callout.svelte`](src/lib/components/Callout.svelte) | The shared warning surface for provider, key, quota, outage, and model-readiness messages. |
| [`src/lib/components/Disclosure.svelte`](src/lib/components/Disclosure.svelte) | The animated "show more" trigger and region. Use it instead of a native `<details>`. |
| [`src/lib/components/RollingNumber.svelte`](src/lib/components/RollingNumber.svelte) | A numeric readout whose digits roll when the value changes, for sliders and counters. |
| [`PageHeader`](src/lib/components/PageHeader.svelte), [`Group`](src/lib/components/Group.svelte), [`Row`](src/lib/components/Row.svelte) | Every page's title block, titled cards, and label-plus-control rows. |
| [`Segmented`](src/lib/components/Segmented.svelte), [`Tabs`](src/lib/components/Tabs.svelte) | Two to four short choices, and switching views inside a page. |
| [`Dialog`](src/lib/components/Dialog.svelte) | Every modal: focus trap, Escape, backdrop, phone bottom sheet. |
| [`Notice`](src/lib/components/Notice.svelte), [`CopiedMark`](src/lib/components/CopiedMark.svelte) | A message with one action at the bottom edge, and the answer to every copy of a dictation. |
| [`InfoTip`](src/lib/components/InfoTip.svelte), [`EmptyState`](src/lib/components/EmptyState.svelte), [`Icon`](src/lib/components/Icon.svelte) | Help on demand, empty lists, and icons from `src/lib/icons.ts`. |
| [`docs/colors.md`](docs/colors.md) | Palette and typography reference. |

Do not define `.btn-primary`, `.btn-ghost`, `.btn-danger`, `.ui-dropdown-*`, or their basic interactive states inside a Svelte component. Add a semantic modifier only for layout or content that the primitive cannot know, such as a menu width or text truncation.

## The look in one page

- **Surfaces.** The sidebar is the darkest plane, the page is lit, cards sit on the page with a 1px `--line` edge and almost no shadow. Do not nest a card in a card; divide with `--line-soft`.
- **Type.** Use the steps in `theme.css`: `--fs-caption` 11.5, `--fs-small` 12.5, `--fs-body` 13.5, `--fs-lead` 15, `--fs-heading` 17, `--fs-title` 24, `--fs-display` 32. Nothing is smaller than 11.5px. Weights are 400, 500, 600. Leave letter spacing alone below 17px. Figures use `ui-num`.
- **Space.** `--s-1` to `--s-10` on a 4px grid. Rows are at least 52px tall, groups are 28px apart, a page header is followed by 24px.
- **Corners.** `--r-xs` 6 for chips and menu options, `--r-sm` 8 for controls, `--r-md` 12 for cards, `--r-lg` 16 for dialogs. Inner corners are concentric.
- **Color.** Ink does the work. `--voice` is only for live and measured things, and in the desktop window it is always the accent the person has, black or white included. The pill shows a voice in the accent too. Status colors always come with a word or icon. Never write a hex value in a component; custom and Omarchy themes replace the tokens.
- **Rearranging.** When a filter changes a list, the rows that stay glide to their new places while the others fold away or open up between them (`home/rearrange.ts`). Results start at the top. Never swap one list for another.
- **Copy.** A label, then at most one short sentence. Anything longer goes in `help` on a `Row`, which shows an info button. Delete text that repeats the label.
- **Motion.** Things respond on press, move a few pixels, and settle in under 260ms. Animate only `transform` and `opacity`. No blur, backdrop filters, or animated shadows: WebKitGTK repaints them in software. The phone dock is the one exception, see [Phone layout](#phone-layout). Exits are faster than entrances. `--ui-ease-spring` is for thumbs, checks, and the pill. Under reduced motion, movement becomes a short fade.

```svelte
<PageHeader title="Sync" />
<Group title="Devices">
  <Row label="Mute my other devices while I dictate">
    <Toggle checked={muting} label="Mute my other devices while I dictate" onchange={save} />
  </Row>
</Group>
```

## Show less

A page opens with one answer and a few controls. Everything else is one click away. Check each page against these before you check its colors.

- **A row is a label and a control.** No caption by default. Write one only when leaving it out could cost someone money, privacy, or data, or when it shows a live value, a state, or an error. If a label needs a caption to be understood, fix the label.
- **No page or section descriptions.** The title and the content say it.
- **Fold what most people never touch.** Use `SettingsFold` in Settings and `Disclosure` elsewhere. Open the fold by itself when something inside it needs attention or search points at it.
- **An info icon is for a fact people look up,** such as what analytics includes. At most two or three on a page.
- **Show one number once.** A figure worth a card is worth the top of the page. The rest belongs on a detail screen.
- **Do not link to what the sidebar already shows.**
- **Say an inherited value in lighter text,** such as "Medium (default)". Pass it to `CompactSelect` as `display`. "Default" alone hides the answer.
- **Report a failed action in a message over the page** with `verenu:error`, so nothing on it moves. An inline callout is for a page that could not load. A message with Undo is a `Notice`, which goes to the same place for about 8 seconds and slides in from the window's bottom edge.
- **Put a form error under its field.** At the bottom of a dialog it points at the wrong thing.
- **A back button includes the title.** The arrow and the name of the page are one button.
- **If it looks like a row, all of it is clickable.** A row that opens or goes somewhere is one button, not a label beside a small chevron.
- **Never highlight a suggestion nobody asked for.** A search list highlights an option only after typing or an arrow key, so Enter cannot add something by surprise.
- **Say what does not apply beside the heading,** such as "Not used while cleanup is off". A banner that appears above a list moves the list out from under the pointer.
- **Keep the keyboard's place.** When an action removes the button that was pressed, move focus to the next one like it.

## Speed limits

Measured in WebKitGTK, where these caused the click lag people noticed.

- Do not put a `box-shadow`, a `filter`, or a rounded `border` on anything that repeats more than about 30 times on a page. Use a background, or `outline` with `outline-offset: -1px`. Draw a grid of hundreds of squares as one SVG path per shade.
- Cards get a 1px border or `--shadow-card`. The large shadows are for the one open popover or dialog.
- One page is mounted at a time. A leaving page does not animate, and at most about 12 elements animate at once.
- An open window that nobody is using repaints zero times a second: no looping animations and no ticking counters.
- A page paints before its data arrives, and no command it waits for takes more than about 50 ms.

## Charts

Insights sets the pattern. The title of a chart says what it shows ("You talk most around 2 PM"). One hue, `--voice`, dimmed, with the bar that matters at full strength. Every chart has a readable axis or labels, a tooltip that also works from the keyboard, and a sensible picture with one day of data. A figure that is an estimate says so in one short line.

- Bars stand on a baseline: flat at the bottom, 4 px corners at the top (`barPath` in `story.ts`), and at most 24 px wide. Only the voice bars, which are Verenu's mark and not a chart, are round at both ends. The Android layout keeps its round bars.
- Bars grow in once and then change shape into the next data (`growing` in `chartMotion.svelte.ts`). They never blink out and start over.
- The tooltip appears in place, then glides from point to point with its column marker (`follows`, `ChartTooltip`). It says the value first and stays above the bars it describes.
- In a ranked list the bar lies behind the name and is flat where it starts. An icon gets its own column before the bars (`rank-name led`), on the page's edge.

## Page layout

Verenu is a tool, not a showcase. Fill a page with what people came for, at normal text sizes: the models in use, the top apps, the devices. Do not fill it with large sentences, artwork, or a list of links to the real content. Motion answers something the person did or something that just happened. One small touch of character on a page is enough, such as the keys in the Home banner.

Home, Insights, and context group pages sit in one centered column, `--page-column` in `src/theme.css`. A page starts with its title on the left and at most one control or readout on the right. Insights has two, the context group and the period, because each needs its own name on screen. The content follows without a description. On Linux the header takes `--native-chrome-below-clearance` as its top margin so the title clears the window controls and stays on the same line on every page. Settings keeps its own narrower measure and the legacy two-pane pages keep `--page-max`; both take the same top clearance, so only their left edge differs.

### Models & providers

One page, id `models`. The old Providers id, `keys`, still opens it, so keep that alias for saved links and setup. The phone has its own page, `PhoneModels`, with a row for every service. The desktop page, `desktopModels/`, is automatic first:

- **Providers, not models.** Each connected provider is one row that says what it does now: Speech, Cleanup, or Backup. A problem and the button that fixes it sit in the same row. Clicking a row opens its models, its key, and the way to remove it.
- **One choice.** Priority is a `Segmented` with Price, Balanced, and Accuracy. `picker.ts` turns it into an order of models across all providers, with backups from the cheapest to the most expensive. Its prices and accuracy ranks only sort, so never show them. What a dictation costs depends on what is said.
- **Paste a key.** `AddProviderDialog` takes a key of any provider, and connects it when the key itself says where it is from. A shape that several providers share, such as `sk-`, is never sent anywhere before someone picks the provider in the list. Without a key, that list leads to the places that give one.
- **This computer is separate.** It is an optional download that steps in last, when nothing online answers, and its row says "offline". It leads only when someone picks it. **Use the fastest provider** is not offered then, because it would send speech online, and it turns off, with a notice, when a change would make it do that.
- **Advanced options.** Exact models, backups, the cleanup prompt, comparing, and everything about local models. The state is the saved `advanced_model_ui`. A model menu groups models by provider, starts with Automatic, and has a Backup button at the end of each model.
- **Never change a choice silently.** An order the picker would not have made counts as picked by hand until someone chooses **Back to automatic**. Speech and cleanup are each left alone until someone changes that one or connects a provider (`saved` in `picker.ts` is empty until then). Nothing is saved by opening the page, unless a retired model has to move or the picker already put that step in order.
- **Few words.** Rows have a name and a state. A sentence belongs in a dialog, a notice, the page before anything is connected, or nowhere. What Speech, Cleanup, and Priority mean is in their tooltips. "API key" is explained once, by `KEY_NOTE`.

### Dictation pill

One capsule covers every state. Its twelve strokes are the only ink: they are voice bars, spokes while transcribing, a ring while cleaning up, a ring that closes stroke by stroke while an on-device model loads, and a check, sign, or line at the end. A new state is a new arrangement of the same strokes in `src/lib/pill/glyphs.ts`, not a new component.

- Positions belong in `layout.ts`, which is pure and tested for overlap on every edge. Do not place anything from CSS.
- Everything that moves is a spring in `engine.ts`, so any state can interrupt any other. Do not add CSS transitions to the capsule, its words, or its position.
- Show words only when they say something the strokes cannot: news, trouble, or a choice. A normal dictation shows none after the first ten.
- The loading ring is paced by how long that kind of model took last time (`loadTimes.ts`), and it always stops short of closing. Only the backend's ready signal closes it, so it never claims a model is ready early. A load that was quick last time gets no words unless it runs long.
- Buttons never move while they can be pressed. That includes opening and closing the hover view.
- When the pill flies to another edge it folds its hover view and lets its words go first. They come back once every part is in its new place, so nothing slides across them.
- Pointing at the pill opens the same capsule a little. It lists the real steps from the backend (`pipeline/steps.rs`), at most one line each, with the time each one took. The chevron adds waits, retries, and backups. Never estimate a step or invent one to fill a gap.
- Errors and warnings are the same pill: a sign, a few words, then **Dismiss** and at most one action in the places and style of Cancel and Finish. The longer explanation opens on hover. Write both in `notices.ts`, never in the backend's words, and keep the short line under about 24 characters.
- When the microphone is muted, silent, or too quiet, its sign takes the check's place inside the Finish button, which still finishes. The words are in the hover view.
- While another device keeps this one silent, the pill is a small speaker with a cross, quieter than the marks of a dictation. Pointing at it opens a row with the name, away from the mark, so the mark stays under the pointer. The whole capsule is the button, and the cross turns into waves when the sound is back. Any dictation on this device takes the pill for itself.
- No shadow, glow, or colored outline in any state. One hairline, `--pill-line`, separates the pill from what is behind it, and must show on black and on white.
- The voice bars follow `pillVisualizer.ts`. Score a change with `scripts/pill-motion/` before keeping it, and watch it against a clip; see [TESTING.md](docs/TESTING.md#the-voice-bars).
- Colors come from the `--pill-*` tokens, plus the accent while speech is heard and `--danger` or `--warning` on a sign.

### Appearance

Appearance is its own Settings section. It shows mode, pill position, accent, interface font, and one row of themes with the rest behind "Show all themes". A choice applies to the whole window at once, so there is no separate preview. A new pill position also moves a pill that is on screen, even during a dictation, and moves the pill in the picker with the same springs. A mode and a theme are both small pictures of the app with its pill, so they read as the same thing in different colors. **No theme** is the first tile and **Turn off theme** sits in the heading while a theme is on. Both return to the mode used before it. On both, the selection ring and check badge fade and scale on separate layers so selection never animates layout. Keep `appearance-option` on the mode radios; the smoke tests select them by that class. Android keeps a compact System, Light, and Dark switch in General. Desktop has the mode only here.

## Standard controls

### Buttons

```svelte
<!-- One obvious next action. -->
<button class="btn-primary" onclick={save}>Save changes</button>

<!-- A secondary, non-destructive action. -->
<button class="btn-ghost" onclick={cancel}>Cancel</button>

<!-- A destructive action. Use an explicit label. -->
<button class="btn-danger" onclick={deleteItem}>Delete history</button>

<!-- Use only when the surrounding control is intentionally compact. -->
<button class="btn-primary btn-compact" onclick={add}>Add</button>
```

| Variant | Use for | Shared behavior |
| --- | --- | --- |
| `btn-primary` | The main action in a local context, such as Save, Add, or Confirm. | Ink surface, strong contrast, hover, disabled state, focus ring. |
| `btn-ghost` | Secondary actions, utilities, external links, and dismiss actions. | Card surface with a visible edge, disabled state, focus ring. |
| `btn-danger` | Confirmed destructive actions only. | Warning surface, filled destructive hover, disabled state, focus ring. |
| `btn-quiet` | The lowest-emphasis action beside other buttons, such as Reset. | No edge until hover. |
| `btn-compact` | A space-constrained button that still has a complete label. | Reduces height, padding, and type size. It is a size modifier, not a visual variant. |

Do not use a standard button for navigation rows, selection cards, tabs, microphone recording, or the dictation pill. Those controls communicate different states and are intentionally specialized.

### Dropdowns

For a plain single-choice select, use [`CompactSelect.svelte`](src/lib/components/CompactSelect.svelte). It is the Insights header dropdown: a bordered compact trigger with a chevron, and a padded menu that flies in. This is the default look for dropdowns in the app.

```svelte
<CompactSelect
  value={range}
  options={[{ value: '7d', label: 'Last 7 days' }, { value: '30d', label: 'Last 30 days' }]}
  label="Date range"
  onchange={(next) => (range = next)}
/>
```

`CompactSelect` also accepts a per-option `description`, a fixed trigger `width` (use it where the label changes with the value, so neighboring text never moves), `menuMinWidth`, and a `menuId`. One menu holds one choice. Two choices are two menus.

The menu opens toward the side with more room and never grows past the nearest scrolling area, so a page does not need its own placement rules. Typing jumps to the closest option, with the menu open or closed.

When a dropdown needs more than a label per option (icons, search, descriptions), compose it from the structural classes with the same anatomy: `ui-dropdown-trigger ui-dropdown-trigger--compact` on the trigger, `ui-dropdown-menu ui-dropdown-menu--padded` on the menu, and the same fly transition. This centralizes visual treatment while allowing each feature to retain typed values, option descriptions, width constraints, and keyboard behavior.

```svelte
<script lang="ts">
  import Dropdown from '$lib/components/Dropdown.svelte';

  let open = $state(false);
</script>

<Dropdown bind:open closeSelector=".example-dropdown">
  <div class="ui-dropdown example-dropdown">
    <button
      class="ui-dropdown-trigger ui-dropdown-trigger--compact"
      aria-haspopup="listbox"
      aria-expanded={open}
      onclick={() => (open = !open)}
    >
      Current option
      <svg aria-hidden="true">...</svg>
    </button>

    {#if open}
      <div class="ui-dropdown-menu" role="listbox">
        <button class="ui-dropdown-option active" role="option" aria-selected="true">Current option</button>
      </div>
    {/if}
  </div>
</Dropdown>
```

| Class | Responsibility |
| --- | --- |
| `ui-dropdown` | Anchors a menu to its trigger. |
| `ui-dropdown-trigger` | Trigger shape, chevron motion, focus ring, and open treatment. Pair with `ui-dropdown-trigger--compact` (the Insights look). Do not combine with `btn-ghost`; that produces a pill button that does not match the app's dropdowns. |
| `ui-dropdown-menu` | Popover surface, stacking, border, shadow, and scroll behavior. |
| `ui-dropdown-option` | Option row, selected state, hover, focus, and text overflow. |
| `ui-dropdown-menu--padded` | Use for compact choice lists that need separated rounded options rather than row dividers. |

Radius comes from three tokens in `src/ui.css` so every trigger, menu, and option agrees: `--ui-dropdown-radius` (trigger), `--ui-dropdown-menu-radius` (popover), and `--ui-dropdown-option-radius`, which is derived from the menu radius minus its padding so rounded options sit concentric with the menu. Never set `border-radius` on a dropdown trigger, menu, or option inside a component. Native `<select class="ui-dropdown-trigger">` gets the same trigger look. Hover, open (accent border), and focus-visible (ring on triggers, inset outline on options) are defined once in `ui.css`.

`Dropdown.svelte` closes on outside click and Escape. Keep feature-local keyboard logic only when it has a real job, such as arrow-key listbox navigation or restoring focus to a particular trigger.

### Callouts

Every warning, error, or notice about a provider, API key, quota, outage, or model must use `Callout.svelte`. Do not hand-roll a tinted box with a `<p>` and a button.

```svelte
<Callout
  severity="warning"
  title="No API key set"
  action={{ label: 'Add API key', onclick: () => openSetupSettings('keys') }}
>Add one before cloud dictation.</Callout>
```

| Prop | Use |
| --- | --- |
| `severity` | `error` for a failure the user must fix (rejected key, failed save). `warning` for something that will block or degrade dictation but is fixable or transient (missing key, quota, outage, model not downloaded). `info` for neutral state (cleanup turned off, refreshing). |
| `title` | Optional short label. Keep the body to one or two sentences that say what happened and what the user can do. |
| `action` / `secondaryAction` | The fix, as a `btn-ghost btn-compact` button. Label it with the verb and object (`Add API key`, `Download model`), never `Fix` or `OK`. Always offer one when the app has somewhere to send the user. |
| `onDismiss` | Adds a dismiss button, for transient notices and toasts. |
| `compact` | Dense surfaces such as a model tile, picker, or form field. |
| `iconHtml` | Trusted inline SVG, such as a provider logo, that replaces the severity icon. |
| `class` | Hook for tests and layout. Spacing between callouts belongs to the parent. |

`error` renders with `role="alert"`; other severities use `role="status"`. Pass `role` to override it. For classified IPC errors, use `severityForKind` and `fixLabelForKind` from `src/lib/errors.ts` so the toast and inline copy stay consistent.

## Phone layout

On Android windows under 840 px, `src/lib/phone/` and `src/phone.css` replace the shell. Shared controls stay the same components.

- Space and type size separate things. Do not put an outline around a group.
- The main action, search, and filters go in the dock above the tabs, not at the top of the page.
- `Dialog`, `CompactSelect`, and `InfoTip` become bottom sheets there. Use them, and back, the pull handle, and the keyboard all work without extra code.
- Changing tabs rolls the dock's controls over with a slight blur (`roll.ts`). Opening a page slides Back in beside them instead. Pass the same snippet as `rootTools` and `pageTools` when a list and its pages share a control, so it stays put. This blur is fine because the layout only runs in Android's WebView.
- A page says one thing and lists what it holds. Details, rare choices, and anything destructive wait in the sheet of the row they belong to, as on Sync (`PhoneSync.svelte`).
- Tap targets are at least 48 px. Use `:active` for feedback, since `:hover` is off in this layout.

## Interaction and motion

| Token or helper | Value | Use |
| --- | --- | --- |
| `--ui-duration-press` | `90ms` | Press feedback. |
| `--ui-duration-fast` | `140ms` | Hover, focus, chevron rotation. |
| `--ui-duration-base` | `200ms` | Thumbs, tabs, and other control movement. |
| `--ui-duration-panel` | `260ms` | Panels and sheets. |
| `--ui-ease-out` | `cubic-bezier(0.22, 1, 0.36, 1)` | CSS control transitions. |
| `--ui-ease-spring` | `cubic-bezier(0.34, 1.4, 0.64, 1)` | A small overshoot for thumbs, checks, and the pill. |
| `MOTION_MS.fast` | `140` | Short Svelte transitions. |
| `MOTION_MS.base` | `200` | Standard Svelte transitions. |
| `MOTION_MS.panel` | `260` | Menu and panel entrance transitions. |

Shared controls must use opacity, color, border, or transform for motion. Do not animate layout properties in CSS. `src/lib/motion.ts` shortens transitions and drops their travel for users who prefer reduced motion; `src/ui.css` shortens its CSS durations to match.

One motion language covers the app. Use the helper that matches what happens, and do not write a new transition for one place.

| What happens | Helper |
| --- | --- |
| A menu opens | `menuPop`. It unrolls from its button and the rows follow, through `menu-row` in `src/ui.css`. |
| A section, form, or list expands | `unfold` instead of Svelte's `slide`. |
| The current item in a list changes | `travel`. The highlight slides from the previous item to the new one. |
| Content of a row or card is replaced | `Swap.svelte`. The old content goes at once, the new content fades in, and the height follows. The button that opened a form turns into **Cancel** in the same place (`SetupToggle.svelte`). |
| Something is searched | `Highlight.svelte` marks the matched words, and the row a result opens stays lit until it has been noticed. |
| A message arrives | `Notice`, which uses `noticeSlide`. |
| A page arrives | `App.svelte` moves the page and its first parts in the direction of the sidebar. Pages add no entrance of their own. The old page is gone at once (`pageGone`) and the new one can be read from its first frame, so the window never looks empty. The same goes for Settings, in both directions: two pages are never on screen together. |

Each one runs once after an action and then stops. Nothing loops while the window is idle.

## Current inventory

Audit performed 2026-08-05. The app contains 172 `<button>` elements, two visually-hidden native `<select>` elements that mirror custom listboxes, 98 static button class combinations, and 106 unique button class tokens. The list below assigns every current token to a design role so a new control can be matched to an existing role before another one is invented.

| Category | Existing classes or roles | Standardization status |
| --- | --- | --- |
| Shared actions | `btn-primary`, `btn-ghost`, `btn-danger`, `btn-compact`, `add-btn`, `btn-clear`, `cal-btn`, `load-older-btn`, `notification-test-send-button`, `simulation-provider-button` | The first four are global in `src/ui.css`. The remaining tokens are layout or feature modifiers on an action. |
| Dropdown anatomy | `ui-dropdown`, `ui-dropdown-trigger`, `ui-dropdown-menu`, `ui-dropdown-option`, `ui-dropdown-menu--padded`, `notification-test-item`, `simulation-provider-item` | Global in `src/ui.css`. Used by language, microphone, app mapping, transcription strategy, local-model memory policy, provider simulation, and notification-test menus. |
| Switches and recording | `toggle`, `mic-btn`, `hf-btn`, `cancel`, `confirm`, `badge`, `key-badge`, `keybind-btn`, `local-meta-toggle` | Shared components or flow-specific controls. Do not flatten recording states into a normal button. |
| Application navigation | `nav-item`, `settings-nav-item`, `settings-back`, `btn-back`, `tab`, `shot-nav`, `dot`, `dl-cancel` | Navigation-specific. Preserve smoke-test selectors. |
| List selections | `dict-row`, `snip-row`, `lang-row`, `app-picker-item`, `language-item`, `mic-item`, `models-dropdown-item`, `profile-drop-item`, `cleanup-drop-item`, `row-drop-item`, `mapping-badge-btn` | Selection controls. Inherit dropdown option styles where they are menu options. |
| Cards and accordions | `pick-card`, `env-card`, `provider-card`, `style-card`, `fork-card`, `tile-head`, `preset-select`, `state-pill`, `muted`, `card-btn`, `accent`, `ghost`, `flip-face`, `front`, `back` | Intentional feature-specific choices. They communicate a selected surface or disclosure state, not a generic action. |
| Inspector actions | `btn-insp-edit`, `btn-insp-delete`, `mapping-delete-btn`, `remove-dot` | Destructive or contextual row actions. Keep feature-local confirmation state. |
| Modal controls | `modal-backdrop`, `icon-btn`, `prompt-modal-close`, `prompt-btn`, `prompt-btn-ghost`, `snippet-nudge` | Modal mechanics and layout vary. Reuse standard action variants for modal footer actions. |
| Form and settings utilities | `appearance-option`, `look-card`, `accent-swatch`, `quick-btn`, `badge key-badge keybind-btn`, `cleanup-off-link`, `language-btn`, `mic-btn`, `models-dropdown-btn`, `notification-test-dropdown-button`, `simulation-provider-button`, `profile-drop-btn`, `cleanup-drop-btn` | Dropdown triggers use the global anatomy. The accent swatches and Appearance picture cards are semantic selection controls. Other controls remain semantic. |
| Setup flow | `main`, `later`, `speak` on shared button variants; the keys drawn by `stage/Keys.svelte` | One page in `src/lib/views/Setup.svelte`. Its rules size every screen's heading, text, and buttons, so screens in `src/lib/setup/scenes/` add no button styles. Each screen has one `data-primary` button, which Enter presses. Screens rise in reading order through the `setup-rise` rules there, so scenes add no entrance animations. The first choices use the shared `Row`, `Segmented`, and `CompactSelect`. |
| Adding a device | The steps in `src/lib/devices/`, on shared button variants | One set of steps for two places: the `devices` screen of setup, and `AddDeviceDialog` from the card on Home. Whoever shows them brings the heading, the picture (`DevicePicture`), and the code (`PairCode`). `HomeHero` holds either that card or the shortcut banner, and turns one into the other. |
| Downloads and providers | `card-btn`, `accent`, `ghost`, `show-more-btn`, `custom-add-btn`, `custom-toggle-btn`, `simple-name`, `model-name`, `add-fallback-btn`, `preset-action-btn`, `prompt-edit-btn` | Feature-specific actions. Reassess only after three matching uses emerge. |
| Permissions and system actions | `perm-action`, `permission-details-toggle`, `permission-refresh-btn`, `btn-repair`, `version-tap`, `desc` | System and permission states need their own semantics and feedback. |
| History and feedback | `copy-btn`, `copy-logs-btn`, `retry-btn`, `load-warning-retry`, `load-older-btn`, `clear-btn`, `sort-pill`, `status-link`, `update-btn`, `update-dismiss`, `toast-close` | Feedback and one-off recovery actions. Prefer `btn-ghost` if a new use has no unique feedback state. |
| Native select mirrors | `profile-select profile-select-hidden`, `cleanup-select cleanup-select-hidden` | Accessibility mirrors for app-mapping custom listboxes. Keep synchronized with their visible dropdown choices. |

## Adoption rules

1. Start with `btn-primary`, `btn-ghost`, or `btn-danger` for a new action. Add `btn-compact` only when density requires it.
2. Use `CompactSelect` for a new plain single-choice dropdown. Only when the options or the selection behavior need more than it supports, start with the five `ui-dropdown` classes and the headless `Dropdown` controller. Give a feature its own behavior only when the selection logic needs it. Put `use:fitMenu` from [`menuFit.ts`](src/lib/menuFit.ts) and `transition:menuPop` on a menu you build yourself, so it opens toward the side with room and stays inside its page.
3. Before extracting another control, confirm the same semantic intent appears at least three times. Similar pixels are not enough.
4. Keep colors, radii, focus states, and core motion in `src/theme.css`, `src/ui.css`, or `src/lib/motion.ts`, never in a copied component rule.
5. Preserve selectors named in `AGENTS.md`'s smoke-test contract, even when their visual treatment moves into a shared primitive.
