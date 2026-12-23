# Ridge privacy policy

Last updated: 22 December 2026. Describes the source code after Ridge 1.4.4; what changed since then is part of the next version.

Ridge is a free, open-source Windows app, built from [Crest](https://github.com/andrealo20/crest) and published at [github.com/Nu-Therabbit/ridge](https://github.com/Nu-Therabbit/ridge). It has no account, no tracking and no usage count: nothing it does reports to its developer or to Crest's.

## What Ridge keeps on your PC

Ridge's data is in `%APPDATA%\io.github.nu-therabbit.ridge` and `%LOCALAPPDATA%\io.github.nu-therabbit.ridge`. A portable copy keeps both in the `ridge-data` folder next to Ridge.exe; if it cannot write there, it uses the two folders above.

- Settings, to-dos, notes, the scratchpad, the Calc sheet, timer presets, themes, the Shelf's list (its text cards, and the paths of its files, not the files), the lyrics cache, the last weather and the other tool data.
- API keys and other secrets, in the Windows Credential Manager under "Ridge/…", also for a portable copy. They are never written to a plain file. Calendar links and CalDAV app passwords are kept there too, as "Ridge/calendar.…", together with the server and user name you saved them for: a CalDAV password goes only to that server (same host and port) and, for iCloud, between Apple's numbered iCloud calendar servers, also when a restored backup names another server. A CalDAV calendar's server address and user name are in the settings.
- The events of your calendars from two months back to about three months ahead (titles, places and times), in `calendar-cache.json`, so the agenda shows offline. The file also holds a short fingerprint of each calendar's address and user name and of a random number that changes when you save its password or link, to notice a change; nothing in it is made from the password or link. Removing a calendar drops its events from the file at the next refresh.
- The last AI usage readings (`usage-cache.json`), and token counts, model names and times added up from your local AI session logs (`usage-logs.json`), without the text of the sessions.
- The charge of your Bluetooth and wireless devices over the last 7 days (`device-battery-pace.json`), to estimate the time left.
- A notice sound of your own, copied to the `sounds` folder, and the translation models and Japanese dictionary you download.
- Which coding agents had Ridge's hooks (`hook-lifecycle.json`), after an uninstall removed them, so they can be put back.
- Screenshots and recordings you take, in *Pictures\Screenshots* and *Videos\Ridge\Recordings*; audio-only recordings of the Recorder tool (off by default; the microphone, the system audio or both, only while you record) in *Music\Ridge\Recordings*. A picture you paste into Ridge is saved in *Pictures\Ridge*. They stay on the PC.
- Backups you make (Settings, General), in *Documents\Ridge\Backups*: your settings, notes, to-dos and the tools' data as plain JSON, without keys, passwords or ICS calendar links. They do hold the server address and user name of CalDAV calendars, and the scripts of custom providers. Ridge sends them nowhere; a Documents folder that OneDrive syncs takes them along. Restore only backups you trust.
- A crash log (`crash.log` in the `logs` folder), written only when the app crashes or hits an uncaught error. It is not sent anywhere.
- Windows' battery report, made only when you click the battery's health in the Hardware tool: Windows writes it to `%TEMP%\ridge\battery-report.html`, Ridge opens it, and the next click replaces it. It holds the PC's name, the battery's serial number and its usage history. It is not sent anywhere.

The clipboard history and the history of live notices are kept in memory only, and so are the temperatures of the last 10 minutes the bar's Temperatures widget draws; all are gone when Ridge quits.

Send to phone (Shelf) opens a small web server on your computer's local network address, only when you press it. It serves the files you picked to whoever opens its link, which holds a random token and is shown as a QR code, and stops after 10 minutes, when the Shelf closes or when you stop it; a download already running finishes. It is plain HTTP, so the files are not encrypted on the network and someone on it could read them; nothing goes through a server of anyone else. The first time, Windows Defender Firewall may ask whether Ridge may use private networks. Windows keeps that rule after Ridge is uninstalled; remove it under Windows Security, Firewall & network protection, Allow an app through firewall.

The bar's Mobile hotspot button (off the bar by default) turns Windows' mobile hotspot on only when you click it, and then shares your PC's internet connection over Wi-Fi with anyone who has the network's name and password, which you set in Windows. Ridge never reads that name or password, nor the devices that connect: it knows only how many there are, and keeps nothing.

The Camera tool (off by default) shows the camera picture only on your screen, while the tool is open. It never records, saves or sends it.

Find on screen reads your screens with Windows' own text recognition, on your PC: the screen copies are dropped as soon as they are read, and the text stays in memory until the page closes. Nothing is saved or sent.

Glass (Settings, Themes; off by default) copies the part of the screen under Ridge's window into memory to draw the open panel as glass: when the pointer rests on the notch (also when it then leaves without opening the panel) or the panel opens another way (a shortcut, the tray menu), again when the panel opens more than 2 seconds after that copy, and again, while the panel is open, if the notch is moved or the glass turns back on without a copy (Glass switched on, presentation mode ended, Ridge shown again). The copy is never saved or sent and never shown in a later opening; it is dropped when the panel closes or the pointer leaves the notch, and when presentation mode starts or Ridge is hidden. While the panel stays open the copy is kept, also while the glass is hidden for a moment, so the glass keeps showing what was behind it when the panel opened, also in a screenshot or a screen share started meanwhile. While it copies, Ridge's notch is left out of other apps' screenshots and screen shares for a few hundredths of a second (about 30 ms, up to about 50 on a 60 Hz screen).

Glass on the closed notch and the capsule (Settings, Themes, **Also the closed notch and capsule** under Glass; off by default; Windows 11 24H2 or later on x64) keeps a live copy of the screen just around the closed notch or the capsule, renewed only when something there changes, up to as many times a second as **Frames per second** says (10 by default, at most 30), using Windows' own screen capture without the yellow border. Windows hands Ridge the part of the screen from its top left corner to the far corner of that area (for the notch, a band along the top edge; for a capsule low on the screen, most of the screen); Ridge reads only the part around the notch or the capsule, keeps it in memory, and each copy replaces the one before. Nothing is saved or sent. The capture stops when the pointer rests on the notch and while the panel is open (the panel takes its own copy, as above), when the notch is hidden, dragged or shown as a line, in presentation mode, over a fullscreen app or in gaming mode, while the screen is off or locked or the PC sleeps, in a remote session, with energy saver on, a contrast theme or transparency effects off, and when Glass or this setting is turned off. Then the last copy is dropped (when the capture stopped because the pointer rests on the notch, once the panel opens). While Glass and this setting are both on (from a moment after Ridge starts), Ridge's notch and capsule, open or closed, are left out of every screenshot, recording and screen share, Ridge's own included, also while the capture is stopped. That holds for the notch's own window only: the copies of the notch on other monitors and the floating timer stay in other apps' captures, unless Hide Ridge from screen sharing and recordings is on, which leaves every Ridge window out. Software that looks for windows hidden from screen capture may flag Ridge or close it while the setting is on, as it may with Hide Ridge from screen sharing and recordings; turn the setting off before using such software.

The taskbar's own Glass (off by default) works the same way with the part of the screen behind the bar, and leaves the bar out of every screenshot, recording and screen share while it is on.

Ridge's sensor reader (Settings, Tools, Hardware; off by default, x64 only) is a small program in *Program Files\Ridge Sensors* that a scheduled task runs as SYSTEM while Ridge shows the CPU's temperature or the fans. It reads the CPU's and the mainboard's sensors through the PawnIO driver, which you install yourself, and hands the numbers to Ridge in memory. It saves and sends nothing. Turning the switch off removes it.

To remove your data, delete the two folders (or the portable folder), the "Ridge/…" entries in the Credential Manager, and the pictures, recordings and backups named above.

## Coding agents

**AI usage** reads the sign-ins and logs that these tools keep on your PC, for the services it shows (Claude, Codex and Antigravity by default, Cursor if you turn it on):

- Claude: the sign-in of Claude Code in its `.credentials.json`. If there is none or it has expired, the one the Claude desktop app keeps, decrypted on your PC as the app itself does, with the key Windows keeps for your account (DPAPI). Both are sent only to api.anthropic.com. A claude.ai session key you paste stays in the Credential Manager and is sent only to claude.ai.
- Codex: the sign-in in `auth.json`, sent only to chatgpt.com, or the limits in Codex's session files.
- Cursor: the sign-in in Cursor's own database, sent only to cursor.com.
- Antigravity: the running app is asked on this PC (127.0.0.1), or its `agy` command, which asks Google itself. Ridge does not read its sign-in.
- The session logs of Claude Code and Codex, for token counts, model names and times.

Ridge only reads these sign-ins: it never renews, changes or saves them.

**Agents** (off by default) lists the Claude Code sessions on this PC from the output of `claude agents`.

**Agent hooks** (Settings, Notices) change an agent's configuration only when you click **Install**, **Update**, **Remove** or **Restore**, when you switch **Codex approval prompts** with the Codex hooks installed, and, for hooks that are installed, to correct the path of `ridge-notify` when Ridge starts. Uninstalling Ridge removes them. The files are Claude Code's `settings.json`, Codex's `hooks.json`, `~/.gemini/config/hooks.json` for Antigravity and `~/.cursor/hooks.json`; the rest of each file stays as it was. While they are installed the agent hands its events to Ridge, with the commands, file paths and questions they contain, over a named pipe on this PC. They are kept in memory only and never sent.

**Custom providers** (none by default) are scripts you add yourself. One runs only after you confirm it, and again only after a new confirmation once it is changed or comes from a backup. It can reach only the site and hosts you approved, over HTTPS, and this PC or your local network only if you allow that. It may send its own key, which stays in the Credential Manager, to those hosts. Add only scripts you trust.

## Which network requests it makes, and when

Every request goes straight from your PC to the service named here. On by default are the AI usage rings and the weather in Overview, whose place comes from your IP address until you pick a city (its switch under Settings → Tools, To-dos and Overview, turns it off). Everything else makes no request until you open it, set it up or turn it on.

| Feature | Sent to | When |
| --- | --- | --- |
| AI usage | api.anthropic.com, chatgpt.com, cursor.com (with your existing local login for each), claude.ai (with the session key you pasted), openrouter.ai, api.deepseek.com, api.z.ai (with the key you entered); the `agy` command on your PC asks Google for Antigravity | While the quota rings show or the tool is open, at most every 2 to 5 minutes, and only for the services you show and are signed in to or have a key for |
| Custom providers | The site and hosts you approved for each script | While its quota shows, at most every 2 minutes, once you have confirmed the script |
| Converter (currencies) | api.frankfurter.dev (reference rates of the European Central Bank and other central banks, no personal data) | When you open the Currency tab, at most once a minute |
| Calc (currencies) | api.frankfurter.dev (reference rates of the European Central Bank and other central banks, no personal data; what you type in the sheet is not sent) | Only when a line names a currency; the rates are then kept for 30 minutes |
| Taskbar (currencies) | api.frankfurter.dev (the same rates) | Once an hour while the exchange rate widget is on the bar, and when you convert a currency in the bar's search |
| Weather | api.open-meteo.com (coordinates), geocoding-api.open-meteo.com (the city you search), get.geojs.io or ipwho.is (approximate location from your IP) | While the weather shows (in Overview, only while its weather is switched on); the location lookup once per start, and never after you pick a city |
| Weather (rain map) | tile.openstreetmap.org (the map of 5, 15 or 30 km around your place, as you choose on it, asked by Ridge itself with its name as User-Agent), api.open-meteo.com (the rain at 99 points around it) | Only while the rain map is open; the map is kept for a day, the rain for 30 minutes |
| Clocks | api.open-meteo.com (the coordinates of your weather location, else your time zone's city, and of each city you added), one request for all of them | While the Clocks tool is open, at most every 30 minutes |
| Calendar | The hosts of the ICS links and CalDAV servers you add (for example calendar.google.com, outlook.office365.com or outlook.live.com, p01-caldav.icloud.com or caldav.icloud.com), with your user name and app password for CalDAV; only the time range is sent, nothing else about you | When you add or edit a calendar, then every 12 minutes while the Calendar tool is on or the Day timeline is on the taskbar or in the closed notch, and when you refresh |
| Hardware | ICMP ping to 1.1.1.1 | Every 2 seconds while the Hardware tool is open |
| Hardware (public IP) | get.geojs.io (the service the weather already uses; it answers with your public IP, which Ridge shows and never saves) | Only when you click **Public IP** in the Hardware tool |
| Lyrics | The sources you turned on in **Settings → Display → Lyrics**, in their order, each with the title, artist and length of the song: lrclib.net (on by default), lyrics.kugou.com (Kugou) and music.163.com (NetEase Cloud Music), both unofficial APIs and off by default | While the lyrics panel is open or a lyrics option of the closed notch is on, for songs up to 20 minutes; each answer is cached |
| Lyrics translation | firefox.settings.services.mozilla.com, firefox-settings-attachments.cdn.mozilla.net (Mozilla's translation engine and models, anonymous; the lyrics are translated on your PC and never sent) | Only when you download the engine and a language's models for **Translate offline** |
| Translate (DeepL) | api-free.deepl.com (Free API key ending in `:fx`) or api.deepl.com (Pro API key), with your DeepL API key in the Authorization header and the text and languages you translate | Only when **Use DeepL** is switched on in **Settings → Tools → Translate**, a key is saved in the Credential Manager, and you press **Translate** or Ctrl + Enter (takes over from the local models) |
| Kanji dictionary | github.com and release-assets.githubusercontent.com (a fixed JMdict release, anonymous) | Only when you press **Download** under Romanisation |

Ridge does not check for updates yet: it has no update feed of its own, so new versions have to be downloaded from its [releases page](https://github.com/Nu-Therabbit/ridge/releases).

The web search in Overview (off by default) makes no request itself: Enter opens the results page of the engine you chose in your default browser, which sends the query to that engine.

Live notices read other apps' Windows notifications on your PC, after you allow it, and never send them anywhere. The bar's Unread widget counts, for the apps you pick, the notifications still in Windows' notification centre; the counts stay in memory and only the apps you picked are saved in the settings. `ridge-notify` talks to Ridge over a local named pipe and makes no network request.

While Ridge's taskbar is on, it reads the badge counts that apps such as the new Outlook or Teams show on their taskbar button from Windows' notification database on this PC (`%LOCALAPPDATA%\Microsoft\Windows\Notifications`). It copies the database to a temporary folder of its own, reads only the badges from the copy (each app's id and its number or symbol), and deletes the copy at once; the copy holds your other notifications too, but Ridge does not read them. The badges stay in memory and are never saved or sent anywhere.

The services above have their own privacy policies. Ridge sends them only what the feature needs, as listed above.

## Contact

Questions about privacy: open an issue at [github.com/Nu-Therabbit/ridge/issues](https://github.com/Nu-Therabbit/ridge/issues).
