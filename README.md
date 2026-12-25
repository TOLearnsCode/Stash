<p align="center"><img src="docs/images/icon.png" alt="Stash app icon" width="128"></p>

<h1 align="center">Stash</h1>

<p align="center"><b>Mac full? Move the stuff you don't use onto an external drive, safely.</b></p>

<p align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/add-dark.png"><img src="docs/images/add-light.png" alt="The main screen: the pocket logo with Drop files or folders here" width="640"></picture></p>

Stash copies your files to your drive, checks every copy, and only then deletes the originals. When you need something again, it goes back exactly where it was.

> This is an early test version. Choose **Keep them** the first time, and keep a backup of anything you can't lose.

## Why not just drag files in Finder?

- **It checks.** Every file is read back from the drive and compared before anything is deleted.
- **It remembers.** One click puts a folder back where it came from.
- **It won't break your Mac.** It refuses to move system folders, app data and Photos libraries.
- **It tells you how long.** The time left updates as your drive speeds up or slows down.

## Download

You need macOS 14 or newer.

1. Get `Stash.dmg` from the [releases page](https://github.com/TOLearnsCode/Stash/releases).
2. Open it and drag Stash into Applications.
3. The app isn't signed with a paid Apple account yet, so macOS will block it the first time. If you're happy to run it, go to System Settings, Privacy & Security, and choose Open Anyway.

## How to use it

1. Plug in your drive and open the app.
2. Drag in files or folders, or press the plus.
3. Stash sorts them into folders by type. You can pick another folder, or keep the same folders as on your Mac.
4. Choose **Keep them** or **Delete them and free up space**.

You can press Stop while it's copying. Nothing is deleted until every file has been copied and checked.

To get something back, open **On my drive** and press **Put back**.

**How sorting works:** code projects go in Projects and other folders in Folders, always whole. Loose files go into Images, Videos, Audio, Documents or Other. Five or more whose names start the same, like "Wizkid - Essence" and "Wizkid - Joro", get their own folder.

**Tidy** sorts what is already on the drive the same way. It shows you the plan first, and leaves folders you named yourself alone.

**Check my files** reads everything on the drive again and tells you if anything has gone bad. **History** shows what you moved, when and where from.

**Using iCloud?** If your Desktop and Documents sync with iCloud, moving files out also removes them from iCloud and your other Apple devices.

**Moving a code project?** Stash can leave out folders like `node_modules` that you can install again. That can skip thousands of tiny files.

**Files only in iCloud** have to be downloaded before they can be copied. Stash tells you how much there is before you start. It clears each one off your Mac again once it has been copied, so a nearly full Mac can still move a big folder. The files stay in iCloud unless you choose to delete them.

## What it looks like

<table>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/sort-dark.png"><img src="docs/images/sort-light.png" alt="Files ready to move, with the folders they will go into" width="100%"></picture><br><b>Sorted by type and name</b></td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/check-dark.png"><img src="docs/images/check-light.png" alt="The check screen, with Keep them and Delete them" width="100%"></picture><br><b>Keep or delete the originals</b></td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/done-dark.png"><img src="docs/images/done-light.png" alt="The finished screen, showing the space freed" width="100%"></picture><br><b>See the space you got back</b></td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/drive-dark.png"><img src="docs/images/drive-light.png" alt="Files on the drive, each with a Put back button" width="100%"></picture><br><b>Put anything back</b></td>
</tr>
</table>

It follows your Mac's light or dark mode.

## Finding what's filling up your Mac

<p align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/clean-dark.png"><img src="docs/images/clean-light.png" alt="The Free up space screen, with Can delete, Can move and Leave alone" width="560"></picture></p>

Open **Free up space** and Stash sorts what it finds into three:

- **Can delete:** duplicates, leftovers from coding tools, app caches, single AI models, and old project copies made by coding agents
- **Can move:** files you haven't used in 6 months, and hidden folders from tools you've stopped using
- **Leave alone:** anything an app or macOS still needs, and project copies with work that isn't saved in git

Tick what you want. Nothing is deleted for good, only moved to the Bin, and one copy of a duplicate always stays.

The [command line version](docs/COMMAND_LINE.md) has it too, as `tuck scan`.

## How it's tested

Every change runs on a real Mac. It moves about 3,000 files to an APFS disk and an exFAT disk, puts them back, and checks that nothing changed.

## Credits

Stash is a modified copy of [Tuck](https://github.com/legendword/tuck) by legendword. This version copies faster, fixes ways files could be lost, has a new design, and adds sorting, the scan, the time estimate and protected folders.

[MIT licence](LICENSE)
