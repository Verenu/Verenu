#!/usr/bin/env python3
"""Builds src-tauri/src/core/insertion/lexicon.bin from SCOWL 2020.12.07 (licenses/SCOWL.txt).

usage: build-insertion-lexicon.py SCOWL_DIR/final src-tauri/src/core/insertion/lexicon.bin

Every entry is a lowercase ASCII word with flags:
  0x20 WORD  an ordinary English word (safe to write in lowercase)
  0x40 NAME  also seen as a capitalised name
  0x80 PICK  an everyday word that people also use as a bare name (Will, Rose, Apple, May): context decides
A word that is almost only a name (dutch, google, peter) loses WORD, so it always keeps its capital.

Layout: 256-byte blocks, sorted, front-coded, each block starts with a full word. Entry = header byte
(flags | shared prefix length) then the suffix bytes, the last one with its top bit set. Header 0 = padding.
A lookup is a binary search over blocks plus one short scan. Nothing is decoded at start-up."""
import os, sys
SRC = sys.argv[1]; OUT = sys.argv[2]
def rd(kinds, levels):
    s = set()
    for k in kinds:
        for l in levels:
            p = os.path.join(SRC, f"{k}.{l}")
            if os.path.exists(p): s |= set(open(p, encoding="latin-1").read().split("\n"))
    return {w for w in s if w and w.isascii() and w.isalpha()}
L = [10, 20, 35, 40, 50, 55, 60]
words = {w for w in rd(["english-words", "american-words", "british-words"], L) if w == w.lower()}
names = {w.lower() for w in rd(["english-proper-names", "american-proper-names", "english-upper", "american-upper", "british-upper"], L + [70, 80]) if w != w.upper()}
S = str.split
# Current vocabulary that the 2020 list lacks or ranks as rare.
words |= set(S("""airfryer airfryers doomscroll doomscrolling binge bingeing ghosting livestreaming rizz upcycle upcycled glamping staycation kombucha dealbreaker dealbreakers app apps backend backends frontend frontends onboarding offboarding changelog changelogs dataset datasets webhook
webhooks timestamp timestamps username usernames dropdown dropdowns tooltip tooltips checkbox checkboxes signup login logins logout
screenshot screenshots refactor refactors refactored refactoring codebase codebases middleware runtime runtimes config configs repo repos
async param params boolean metadata localhost hotfix rollout rollouts standup standups livestream podcast podcasts selfie selfies emoji emojis
hashtag hashtags chatbot chatbots voicemail voicemails carpool gluten vegan vegans esports crowdfunding coworking coworker coworkers
geolocation tokenizer autocomplete autosave autocorrect plugin plugins paywall influencer influencers vape vlog rideshare
walkthrough walkthroughs workaround workarounds subfolder subfolders whitespace linter unmute unsubscribe unfollow prefetch preload
km kg cm mm ml mg lb lbs oz kph mph sec secs min mins hr hrs pls plz ok okay yeah yep nope gonna wanna gotta kinda sorta btw tbh lol
timezone timezones filesystem filesystems namespace namespaces keyring keyrings pathname pathnames dictation transcription ebook ebooks wifi touchpad trackpad trackpads smartwatch upvote downvote"""))
# Almost only names: writing them in lowercase would look like damage.
words -= set(S("""afghan afghans alps amazon amazonian antarctic arctic ares aspen auburn balboa barbie barney baptist baptists basque basques
bates batman becquerel beryl billy bobby bob bolivar bologna brad braille buddha bursa byzantine canton carter catholic catholics chihuahua
christian christians cheerios chuck clement clementine communion cooper cox crick curt danish danes dalmatian debs degas derrick dido
dirk doberman dobro dubai dumbo dutch eddy english ester felicity fritz french frenchman frenchmen galilee german germans germanic glen google goth graham
grimes guinea gypsy hank harry hays hector hessian hogan homer hoover intel italian japan jasper jeep jenny jerseys jimmy joey john johnny johns
ken sonny tad matt barb ford chandler republican republicans democrat democrats holocaust renaissance pentagon lakers joule july june kaiser kelvin khan kohl lanai lassie latin lee levy louvre lulu lynch madden madras manila manilla maria marina mars martin mason
mecca medicaid medicare medusa meg mickey mike mongol mongolian mongols monsieur moor moors morocco napoleon neanderthal nelson nestle
newton nick nickelodeon nimrod noel oxford pablum palisades panama persian peter peters philistine phoebe phoenix playboy pooh protestant protestants
pueblo puritan puritans rainier rhea rick roger rogers roman romans romeo rome sally sanders sears sheila shanghai sims smith smuts snoopy
soviet soviets spartan sprite stein sterling superman swede swedes swiss ted teddy terry thanksgiving thatcher tim timothy titanic tom tony troy tyre
tucker turkish twain twitter ulster valentine veronica viking vikings vogue wales walt warren welsh wellington xerox yahoo zeus zinfandel
mon tue tues thu thur thurs fri jan feb apr aug sept oct nov dec android playwright angelica anchorage calliope charlie colleen cupid davenport dell dickens garner hertz myrtle pascal randy savanna seine somerset stetson tangier wright yule bible python java docker china god winnie oriental orientals catalan spanish hebrew arabic hindi hindu hindus jew jews jewish muslim muslims buddhist buddhists islam islamic
mormon mormons texas texan yankee yankees yank yanks hercules chevron corvette chianti bordeaux siamese slav slavic tibetan
christmas easter halloween hanukkah ramadan monday tuesday wednesday thursday friday saturday sunday january february april september october
ben dan ana eva leo tim sam coke lakers marines senate pope pixel
november december"""))
names |= set(S("""english french german danish dutch welsh spanish monday tuesday wednesday thursday friday saturday sunday january mon tue tues thu thur thurs fri jan feb apr aug sept oct nov dec
february coke lakers marines senate pope pixel ben dan ana eva leo tim sam reading
march april may june july august september october november december christmas easter halloween hanukkah ramadan"""))
# Everyday words that also stand alone as a person, a company, a product, a country or a month. No frequency
# list separates these from the 700 surnames that happen to be words (Short, Case, Rather), hence a list.
pick = set(S("""will mark bill rose grace hope faith joy frank jack pat rob sue dawn amber ruby pearl iris ivy lily daisy violet olive
chase drew grant art dean gene guy miles ray rich rusty wade chip buck don heather holly ginger jade penny carol charity angel
sandy robin jay reed cliff dale lance max norm pierce victor basil rocky sunny melody harmony eve misty crystal jean josh jasmine hazel
hunter aurora chandler foster drake griffin potter baker carver fisher rosemary rowan wren nova phoenix trinity fern laurel dolly molly kitty patty peg fay sterling duke earl ward trey skip dot dusty candy cherry marge jewel
wed sat sun
mom mum mama mommy mummy momma dad daddy papa grandma grandpa granny gran nana god santa
ana ben eva leo lee sam tim autumn summer sage destiny sherry van woody medium threads render preview obsidian discover paramount vans southwest arsenal snowflake prime queen
opus sonnet haiku grok brook clay kit lane mick opal viola willow heath
apple target react svelte swift rust python java ruby slack zoom notion windows word excel teams outlook chrome edge safari discord signal
dodge jaguar boulder buffalo cork uber square stripe shell oracle meta docker flutter unity unreal steam visa delta sprint subway ford dove tide fox cursor copilot
gemini linear spark kindle echo alexa twitch reddit vine django flask kotlin scala perl julia ember electron angular express vault
turkey china polish chile jordan jersey georgia giants march may august mercury saturn venus earth congress parliament trump bush"""))
words |= pick - set(S("ana ben eva leo lee sam tim southwest vans paramount opus grok phoenix uber python java docker china god django kotlin scala jordan georgia josh julia alexa reddit gemini saturn copilot jasmine")); names |= pick; pick &= words
entries = {w: (0x20 if w in words else 0) | (0x40 if w in names else 0) | (0x80 if w in pick else 0) for w in words | names if len(w) < 32}
BLOCK = 256; out = bytearray(); cur = bytearray(); prev = ""
for w in sorted(entries):
    n = 0
    if cur:
        while n < min(len(prev), len(w) - 1) and prev[n] == w[n]: n += 1
    def enc(n):
        s = bytearray(w[n:].encode()); s[-1] |= 0x80
        return bytes([entries[w] | n]) + s
    e = enc(n)
    if len(cur) + len(e) > BLOCK:
        out += cur.ljust(BLOCK, b"\0"); cur = bytearray(); e = enc(0)
    cur += e; prev = w
out += cur.ljust(BLOCK, b"\0")
open(OUT, "wb").write(out)
print(len(entries), "entries,", len(out), "bytes")
