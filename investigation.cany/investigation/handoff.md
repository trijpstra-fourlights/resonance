# Handoff

Turn of 2026-11-13 (evening). The person reported four things in one message; all four are fixed in the build, which now states 1.27.0 on every copy.

WHAT WAS DONE
1. The stretch: a record is only ever called a stretch, and only ever offered by the stretch slice, when the person's own history has not touched it (never launched, by an artist never played). The old rule measured distance with the catalogue's rarity weight (Idf ln(n/(1+df)), floored 0.05), so the artist whose records fill the catalogue scored as the least familiar music in it, and ties fell back to the score order — the engine's favourites. That is exactly the report. Pinned by taste::tests::a_record_from_an_artist_you_play_most_is_never_a_stretch (both shelves), and two tests that encoded the old rule were corrected.
2. The batch is never handed over short: whatever the stretch pool cannot fill comes from the near list and is left unmarked.
3. The wheel: the button may go down anywhere, the middle included, and with it held down, moving brings each suggestion to the middle as the selected one. Letting go does nothing. src/dial.rs (QuickPick now keeps only 'selected') and android ui/Dial.kt.
4. The swipe-it-off wave-off is removed on both copies; replacing a suggestion is a plain button (DialAction::ReplaceSuggestion / PillAction("Replace suggestion")). features.json row waved-away-wheel is KEPT with a note, as that file's own rule requires.
5. The phone's sign-in: the in-app WebView is gone (it came up blank); the screen always draws itself (it used to return before drawing when no sign-in was in flight — a blank screen); MainActivity hands the WHOLE address to OAuth.parseRedirect (it read only getQueryParameter("code") and dropped every other shape in silence). Evidence: the original reads Intent;->getDataString() in QobuzDeepLinkActivity.onCreate (classes.dex code-unit 0076, ev_d459cd16ebe0e889e5203d78e807e356b28008d98fb62c37e0a493233cfdd0c1); its own deep-link scheme is qobuzapp (ev_ea7139094cb09b50f00eb6bddca9c73bb461ca7eee5d140d30a3c025a310131c).

VERIFIED
* cargo build / --release clean; cargo test 142 passed 0 failed; dial/taste tests for each change; --feature-check 33 rows present everywhere; --version-check every copy 1.27.0 / 12700.
* Phone copy: :app:compileDebugKotlin and :app:testDebugUnitTest (65 tests, 0 failed).
* New switch:  prints the batch the engine would offer right now, each row's stretch flag, plays here and why — this is how 'not sure what is happening there' is answered without the window. Run against the signed-in account it showed 12 rows, 10 stretches, none of them by an artist with a play here.
* rebuild_check: build passed, app-screenshot passed (1350x1461), mechanics passed (281 values).

LEFT OPEN / TRAPS
* unk_f99276d70f4893f4 (new): which half of the reported phone sign-in failure was the blank in-app page and which was the single-parameter reader — both are fixed but no real phone was watched, so they were not separated. The emulator on this machine (emulator-5554) has the account signed in, so the return path can be exercised there next turn.
* unk_89ff9bfac1dc402c still open (emulator's first-track latency).
* Traps: mechanics.json names the version in three rows (current version / phone build version / version every copy states / phone versionCode for X) — bumping Cargo.toml without those fails the mechanics check. checks/deep27/ca.sh passes --project <investigation.cany> for most tools, but rebuild-check takes its own --project and wants the WORKSPACE folder (the one holding craft.json), not the .cany folder.
* The person's own listening was not reproduced here (this computer has 2 saved plays); the fix is pinned by a synthetic catalogue shaped like the report.
