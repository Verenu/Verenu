/**
 * What someone pastes into Claude Code, Codex or another agent on their computer. This is the app's only
 * copy; verenu.com shows the same text from `src/content/agentPrompt.js`, so change both together and have
 * an agent do a dry run. Steps 3 and 4 follow Agent-Skills/verenu-control/SKILL.md.
 */
export const AGENT_PROMPT = `Set up Verenu on this computer. It is a free, open source dictation app.

1. Skip this step if Verenu is installed and has an agent-skill folder. Otherwise get the newest release from https://github.com/Verenu/Verenu/releases/latest and check it against SHA256SUMS.txt. Install it and open it.
2. If the setup in the app is not finished, I go through it and tell you when I am done. I type API keys there, never here.
3. Verenu comes with a skill for agents, in its agent-skill folder. Use it for step 4, and ask me if you should keep it for later.
4. Look at which apps I use. Suggest context groups for them, like casual in chats and tidy in mail, and set up the ones I pick.

Ask me before you use admin rights, get past a security warning or change anything else.`;
