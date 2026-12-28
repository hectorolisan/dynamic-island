# Privacy policy

Last updated: 2026-12-28

desk-island (the `dynamic-island` project on GitHub) has no account, no ads, no analytics and no server of its own. The developer
receives nothing from it and never sees your data. It is not sold or shared with anyone: the only outside services it talks to are listed below.

## What stays on your computer

- **Clipboard history**: kept in memory and gone when the app closes. Only the texts you pin are saved. On Windows and macOS, entries
  that password managers mark as private are skipped.
- **Reminders, notes and settings**: files in the app's data folder.
- **Alerts**: the last ones are saved. Those of Claude Code hold the name of the project folder and of the session, those of Codex the first
  line of its last message.
- **Time per app** (Windows): off until you turn it on. It keeps app names and seconds for a week, and turning it off deletes them. Window
  titles are not saved; for some Windows apps, their name is taken from the end of the title.
- **What is playing, system stats and connected radios**: shown and not saved.
- **File search and converter**: the names of the files in your user folders are listed in memory for searching. Files you convert are
  read and written on your computer.
- **Color picker**: on Windows it takes a picture of the screen when you press its button, only to show it while you choose. It stays in
  memory until you click or cancel and is never saved.
- **Claude Code and Codex**: their local logs and session files are read to count usage and show alerts. Your conversations are not sent
  anywhere.

## What the app asks the internet

Requests go from your computer to these services over HTTPS. As with any website, they see your IP address.

| Service | When | What is sent |
| --- | --- | --- |
| [Open-Meteo](https://open-meteo.com/en/terms) | Only when you search for a city, and for its weather once you pick it | The name you typed, the app's language and the city's coordinates. Your location is never read |
| [GitHub](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement) | Every 2 minutes, only if you set a token or are signed in to the GitHub CLI | Your own token, to read your notifications and contributions |
| GitHub | Every 6 hours, except in the Microsoft Store version | Nothing about you: it asks for the latest release |
| [Anthropic](https://www.anthropic.com/legal/privacy) | When the AI tab opens, only if you are signed in to Claude Code | Your own Claude Code login, to read your usage limits |

When the Claude Code login has expired, the app renews it with Anthropic and saves the new one in Claude Code's own file, so both keep
working. The app keeps no copy of that login or of the GitHub token.

## Your choices

- **Weather**: remove the city in its tab, or hide the tab in settings.
- **GitHub**: remove the token or sign out of the GitHub CLI, then restart the app.
- **Anthropic**: hide the AI tab in settings, or sign out of Claude Code.
- **Clipboard**: hide its tab in settings and it stops being read, or clear the history.
- **Everything saved**: it is plain files in the app's data folder, protected by your user account, that you can open or delete at any
  time. Uninstalling the Microsoft Store version deletes them; with the downloaded one, delete the folder yourself.

## Changes and contact

Changes to this page are public in its [history](https://github.com/hectorolisan/dynamic-island/commits/main/PRIVACY.md). For questions, open
an issue at <https://github.com/hectorolisan/dynamic-island/issues>.
