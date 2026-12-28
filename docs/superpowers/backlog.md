# Backlog

Left over from plan 1 (voice that speaks), for later.

0 matches for 'minor (deferred)'
- Setting for extra time between words, in percent, rendered by the model (pause symbols / longer duration), not by cutting audio. The user asked for this after everything else works.
- The GPU engine gives no attention, so word highlighting there falls back to an estimate.

Left over from plan 2 (settings panel and cloning):

- A damaged `settings.json` also removes the start-at-sign-in entry.
- The panel wipes the reason a delete failed as it redraws the list.
- A preview can start after the window is closed or the tab changed.
- A hand-set wait that matches no choice is saved back as "never".
- A voice can be reported as failed though it was added (registry sync error).
- Discard leaves "Make the voice" enabled with no recording.
- Only one `.bad` copy is kept, and the panel does not say the list was damaged.
- Saves are not flushed before the rename.
- Voice names like "Nul" or "Con" give file names Windows reserves.
- A request for the window can be lost in the first instant of start-up.
- Screen readers: rows' controls do not name the voice; errors are not announced.
- blue-rs names "MamboTTS" in the unreadable-audio message.
