# Privacy policy

Last updated: 2026-12-23

Dynamic Island has no account, no ads, no analytics and no server of its own. The developer receives nothing from it.

## What stays on your computer

- **Clipboard history**: kept in memory and gone when the app closes. Only the texts you pin are saved. Entries that password managers
  mark as private are skipped.
- **Reminders, notes, settings and alerts**: files in the app's data folder.
- **Time per app**: off until you turn it on. It keeps app names and seconds for a week, never window titles or what you do in them,
  and turning it off deletes it.
- **File search and converter**: names of files in your user folders are listed in memory while you search. Files you convert are read
  and written on your computer.
- **Claude Code and Codex**: their local logs and session files are read to show usage and alerts. Your conversations are not copied or sent.

## What the app asks the internet

Requests go straight from your computer to these services, which see your IP address as with any website:

| Service | When | What is sent |
| --- | --- | --- |
| [Open-Meteo](https://open-meteo.com/en/terms) | Only after you pick a city | The city you typed and its coordinates |
| [GitHub](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement) | If you gave a token or use the GitHub CLI | Your own token, to read your notifications and contributions |
| GitHub | Every 6 hours, except in the Microsoft Store version | Nothing about you: asks for the latest release |
| [Anthropic](https://www.anthropic.com/legal/privacy) | When the AI tab opens, if you signed in to Claude Code | Your own Claude Code login, to read your usage limits |

## Your choices

Unpick the city, sign out of the GitHub CLI or Claude Code, or hide the tabs you do not use in settings. Uninstalling the Microsoft Store
version deletes its data; with the downloaded one, delete its data folder too.

## Contact

Open an issue at <https://github.com/hectorolisan/dynamic-island/issues>.
