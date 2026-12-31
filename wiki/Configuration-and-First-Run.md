# Configuration and First Run

Welcome to Mimick for Linux! This guide provides detailed instructions on how to configure and use the application to automatically back up your local photo and video directories to your Immich server.

---

## 1. Getting Started

### The System Tray Icon

Once the application is running, the Mimick tray icon will appear in your system tray (usually at the top right on GNOME/KDE).

*If you are using GNOME and don't see system tray icons, ensure you have the "AppIndicator and KStatusNotifierItem Support" GNOME extension enabled. Stock GNOME does not support StatusNotifier tray icons out of the box.*

Clicking on the tray icon reveals a menu:

<div align="center">
  <img src="https://raw.githubusercontent.com/nicx17/mimick/main/docs/screenshots/tray-menu.png" width="40%" alt="Tray icon menu" />
</div>

* **Settings**: Opens the configuration and status window.
* **Pause / Resume**: Temporarily stop uploads without quitting the app, then continue later.
* **Sync Now**: Trigger an immediate rescan of watched folders and queue any eligible files right away.
* **Quit**: Safely shuts down the application and stops all background syncing.

You can also use the launcher action for **Quit Mimick** to stop the already-running app without opening the settings window.

The tray icon uses a single static icon regardless of sync state. To check current status, open the Settings window and look at the Status page. Dynamic tray icon states (idle / syncing / paused / error) are not yet implemented.

---

## 2. Configuring the Application

### Accessing Settings

Right-click the tray icon and select **Settings**, or launch with `mimick --settings`.

The settings window is split into two pages:

* **Settings**: Server, Watch Folders (with each folder's rules), Uploads, App, the library sections when the Library View is on, and Troubleshooting
* **Status**: a headline with **Sync Now**, **Pause**, and **Queue…**, each watched folder's state, and failed uploads and errors when there are any

New users see three numbered steps at the top of Settings. On narrow windows the Status/Settings switcher moves to the bottom.

The window follows your desktop appearance preference, so it can render in either light mode or dark mode depending on the system theme.

### Server

<div align="center">
  <img src="https://raw.githubusercontent.com/nicx17/mimick/main/docs/screenshots/settings-server-and-watch-folders.png" width="60%" alt="Connectivity settings" />
</div>

1. **Internal URL (LAN)**: Enter the local IP address of your Immich server (e.g., `http://192.168.1.10:2283`). Can be toggled on/off.
2. **External URL (WAN)**: Enter the public address (e.g., `https://immich.yourdomain.com`). Can be toggled on/off. At least one URL must always remain enabled.
3. **API Key**:
    * Open your Immich Web Interface in a browser.
    * Go to **Account Settings** → **API Keys**.
    * Click **New API Key**, give it a name (like "Linux Desktop"), and click Create.
    * Make sure the key includes the required scopes for your setup, or grant `all` for full functionality. See [API Key Security & Required Permissions](#api-key-security--required-permissions) for the granular per-feature mapping.
    * Copy the key and paste it into the API Key field in Mimick.
    * *The key is stored securely using the `oo7` crate (encrypted portal file in Flatpak, or D-Bus Secret Service native). On non-GNOME/KDE desktops you may need to configure the Secret portal first -- see [Keyring Setup](Keyring-Setup).*
4. **Custom Proxy Headers** *(optional)*: Add custom HTTP headers (such as Cloudflare Access service tokens) scoped to **WAN only (External)**, **All (LAN & WAN)**, or **LAN only (Internal)**. Header values are stored in the system keyring.
5. **Client Certificate & TLS (mTLS)** *(optional)*: Expand this row when your reverse proxy requires mutual TLS client authentication or uses a private CA:
    * **Route Scope**: Choose **WAN only (External)** (default, matching the Immich mobile app's WAN mTLS), **All (LAN & WAN)**, or **LAN only (Internal)**. Public map and place-search hosts never receive your client certificate.
    * **Certificate Format**: Choose **PKCS#12 (.p12 / .pfx)** (bundle containing both client certificate and private key) or **PEM Certificate + Key** (a combined PEM file or separate certificate and private key PEM files).
    * **Certificate Password**: Export password for `.p12`/`.pfx` files or passphrase for encrypted PEM private keys (stored in your desktop keyring).
    * **Custom CA Certificate** & **Allow Self-Signed Server Certificates**: Trust an internal Root CA (`.pem`, `.crt`, or `.der`) or skip chain verification on the selected route.

**Test Connection**: Verifies connectivity by pinging the Immich `/api/server/ping` endpoint (using any unsaved custom headers and mTLS certificate settings currently entered in the form), confirming a valid `{"res": "pong"}` JSON response to ensure you are talking to an actual Immich server rather than a captive portal. The result shows in the **Connection** row.

**Save and Connect**: Saves the URLs and API key and connects with them. These are the only settings that wait for a button; see [Saving Changes](#saving-changes).

### Choosing Folders to Watch

1. Under **Watch Folders**, click **Add Folder…**.
2. Select a local directory (e.g., `~/Pictures`, `~/Videos/Exports`).
3. The application monitors these folders recursively.
4. **Upload Target**: Expand a folder's row and press the **Upload Target** button. Pick **Library (No Album)**, **Default (Folder Name)** to name the album after each folder, or an existing album; type a name to filter, or to create a new album.
5. **Folder Rules**: In the expanded row, press **Rules** next to **Folder Rules** to open the rules dialog:
    * **Sync**: **Sync Method** (**Full Sync**, **Upload Only**, or **Download Only**) and the folder's own **When Mimick Starts, Check**
    * **Deletions**: **Delete from Immich Too** and **Delete from This Folder Too** (not available yet)
    * **Files**: **Skip Hidden Files**, **Upload XMP Sidecars**, **Largest File in MB**, and **Only These Types**, a comma-separated allowlist like `jpg, png, mp4`
    * **Location**: **Upload Location** (**Disabled** by default, **Current Device Location** via the desktop's XDG Location service for live uploads and manual uploads into linked albums, or **Specific Location** chosen with the full searchable map picker — works even when Library View is turned off) and **Overwrite Existing Location** (off by default so files that already carry GPS/XMP coordinates keep them)

| Watch Folders List | Upload Target | Upload Target Search |
| :---: | :---: | :---: |
| ![Watch folders](https://raw.githubusercontent.com/nicx17/mimick/main/docs/screenshots/settings-watch-folder-expanded.png) | ![Upload target picker](https://raw.githubusercontent.com/nicx17/mimick/main/docs/screenshots/upload-target-picker.png) | ![Upload target search](https://raw.githubusercontent.com/nicx17/mimick/main/docs/screenshots/upload-target-search.png) |

<div align="center">
  <img src="https://raw.githubusercontent.com/nicx17/mimick/main/docs/screenshots/folder-rules.png" width="50%" alt="Folder rules dialog" />
</div>

Flatpak builds only have access to folders that you add through this picker. If you are upgrading from an older build that had wider filesystem access, remove and re-add existing watch folders once.

Portal-backed folders may appear by folder name in the UI and logs instead of showing the raw `/run/user/.../doc/...` sandbox path.

### Nested Watch Folders

You can add both a parent folder and a subfolder as separate watch entries. Mimick uses the most specific matching path when deciding which album and rules to apply to a file.

For example, if you watch `~/Pictures` (album: **All Photos**) and also `~/Pictures/iPhone` (album: **iPhone**), files inside `~/Pictures/iPhone` use the **iPhone** album and its rules. Files elsewhere under `~/Pictures` use the **All Photos** album.

There is no limit on nesting depth. If a file matches multiple watch paths, the longest matching prefix wins.

### Startup Behavior

<div align="center">
  <img src="https://raw.githubusercontent.com/nicx17/mimick/main/docs/screenshots/settings-uploads-and-app.png" width="60%" alt="Behaviour settings" />
</div>

Use the **Run on Startup** switch in the **App** section if you want Mimick to launch automatically when you log in.

* Flatpak builds ask the desktop for permission using the background portal.
* Native builds create `~/.config/autostart/dev.nicx.mimick.desktop`.

In the **Uploads** section you can also turn on:

* **Pause on Metered Networks**: Mimick defers uploads while the system reports a metered connection (through the network portal in the Flatpak).
* **Pause on Battery**: Mimick defers uploads while the system appears to be running on battery.

### Background Sync

The **Background Sync** switch controls whether Mimick keeps running when you close its last window, whether that's the library or Settings.

* **Enabled**: closing the window hides it. Mimick keeps syncing in the background and remains accessible from the tray.
* **Disabled (default)**: closing the last window quits Mimick. Mimick only runs while a window is open.

Quitting doesn't lose uploads. An upload in progress gets a few seconds to finish; one that doesn't is saved and uploaded again the next time Mimick starts. Files that were still waiting their turn upload with the next **Sync Now**, since they aren't in the sync index yet.

If you disable Background Sync and also enable Run on Startup, Mimick will launch on login but quit as soon as you close the window. Re-opening it from the launcher starts it again.

### Quiet Hours

The **Quiet Hours** switch in the Uploads section pauses uploads during a nightly window. Set **From** and **Until** to whole hours, shown as times like 22:00 (using your local clock).

* Uploads in progress when the quiet window begins are paused at the next worker cycle, not interrupted mid-file.
* Uploads resume automatically when the local clock passes the **Until** hour.
* Wrapping windows are supported: **From** 22:00 **Until** 06:00 pauses until 06:00 the next morning.
* Setting **From** and **Until** to the same hour disables the window even if the switch is on.
* Quiet hours interact with other pause conditions — if the app is also manually paused or paused by a metered-network policy, it stays paused for the other reason after the quiet window ends.

The quiet hours check runs on the local system clock. Timezone changes while the app is running take effect on the next worker cycle.

### When Mimick Starts, Check

**When Mimick Starts, Check** in the Uploads section controls how thoroughly Mimick rescans watch folders when it launches. Each folder can choose its own in its Folder Rules.

| Mode | Behaviour |
| :--- | :--- |
| **All Files** | Scans every file in every watch folder regardless of when it was last modified. Suitable if you want a complete audit on each launch. Slowest on large folders. |
| **Changed in the Last 7 Days** | Scans files modified in the last 7 days. Faster than All Files but may miss older files added while the app was not running. |
| **New Files Only** | Only processes files not already present in the local sync index. Fastest; does not re-check files that were previously seen even if their content changed. |

The default is **All Files**. If startup is slow on a large library you can switch to **New Files Only** once the initial sync is complete.

### Saving Changes

Settings save as soon as you change them and apply to the running app immediately, including watch folders, upload targets, folder rules, parallel uploads, quiet hours, and pause policies.

Server details (API key and server URLs) are the exception: they take effect only when you press **Save and Connect**, so a half-typed address or key is never used.

### Closing vs Quitting

* Closing the window keeps Mimick running in the background when **Background Sync** is on, and quits it when it's off (see [Background Sync](#background-sync)).
* **Quit Mimick** in the main menu fully exits Mimick.

### Status Page

<div align="center">
  <img src="https://raw.githubusercontent.com/nicx17/mimick/main/docs/screenshots/status-page.png" width="60%" alt="Status and health dashboard" />
</div>

The **Status** page groups the live actions you may want while Mimick is already running:

* **Sync Now** to trigger an immediate watched-folder scan
* **Pause / Resume** to stop and continue uploads manually
* **Queue…** to open the Queue Inspector for failure recovery
* **Retry** next to failed uploads, shown only when some failed

The headline shows what is currently happening:

* **Up to Date** — Nothing is uploading. Shows when the last upload finished.
* **Uploading 3 of 40** — Shows the current filename and a progress bar for the active batch.
* **Paused** — Mimick is intentionally holding uploads. The line below shows the pause reason, such as a manual pause, quiet hours, metered network, or battery-power policy.
* **Waiting for Immich** — Some uploads failed; they retry when the server is reachable.

**Export Diagnostics** for support bundles is in **Settings → Troubleshooting**.

### Queue Inspector and Recovery

<div align="center">
  <img src="https://raw.githubusercontent.com/nicx17/mimick/main/docs/screenshots/queue-inspector.png" width="60%" alt="Queue inspector" />
</div>

Inside it you can:

* review recent queue events from the current session
* see failed items waiting to be retried
* retry one failed item
* retry all failed items
* clear the failed queue

This is useful when a server outage, permission issue, or bad file temporarily blocks uploads.

### Diagnostics Export

Use **Export Diagnostics** in **Settings → Troubleshooting** when you need a support snapshot.

The export creates a timestamped `mimick-diagnostics-*` folder containing redacted support files:

* `summary.txt`
* `config.redacted.json`
* `status.redacted.json`
* `retries.redacted.json`
* `synced_index.redacted.json`
* `log.redacted.txt`
* `privacy-note.txt`

The API key, server addresses, and full local paths are left out. `log.redacted.txt` is the end of Mimick's log with the API key, server addresses, and your home folder replaced; read it before you share it. To capture more, switch on **Detailed Logs** in the same section, reproduce the problem, then export; switch it off afterwards, since the log grows faster.

---

## Library View

Mimick includes a library browser for albums, Explore, and search. It is on by default for new installs: until you connect to a server Mimick opens Settings on the setup steps, then opens the library once **Save and Connect** succeeds. After that, **Open Library** under Save and Connect, or **Ctrl+,** from the library for the other way, moves between the two.

<div align="center">
  <img src="https://raw.githubusercontent.com/nicx17/mimick/main/docs/screenshots/settings-uploads-and-app.png" width="60%" alt="Library View setting under App" />
</div>

To switch it on or off, use **Settings → App → Library View** (the tray menu entry changes after a restart). See the [Library View user guide](Library-View-User-Guide) for full usage documentation.

| Photos Page | Explore Page |
| :---: | :---: |
| ![Photos](https://raw.githubusercontent.com/nicx17/mimick/main/docs/screenshots/photos-timeline.png) | ![Explore](https://raw.githubusercontent.com/nicx17/mimick/main/docs/screenshots/explore-page.png) |

**Extra permissions:** Library browsing requires **Asset Read** and downloads require **Asset Download**.

---

## 3. How Syncing Works

See [Sync Behavior](Sync-Behavior) for sync methods, startup scans, live monitoring, and retries.

---

## 4. Advanced Configuration

### Manual Configuration (JSON)

The configuration is stored in a JSON file located at:

`~/.config/mimick/config.json`

(Inside flatpak, this path is `~/.var/app/dev.nicx.mimick/config/mimick/config.json`).

### File Structure

```json
{
    "watch_paths": [
        "/home/user/Pictures",
        {
            "path": "/home/user/DCIM",
            "album_name": "Phone Uploads",
            "rules": {
                "ignore_hidden": true,
                "max_file_size_mb": 500,
                "allowed_extensions": ["jpg", "png", "mp4"]
            }
        }
    ],
    "internal_url": "http://192.168.1.10:2283",
    "external_url": "https://immich.example.com",
    "internal_url_enabled": true,
    "external_url_enabled": true,
    "run_on_startup": false,
    "pause_on_metered_network": false,
    "pause_on_battery_power": false
}
```

### Properties

| Key | Description | Example |
| :--- | :--- | :--- |
| `watch_paths` | A list of selected directories to monitor recursively. Entries may be plain strings for older configs or objects containing `path`, optional album targeting fields, and `rules`. In Flatpak builds, add them from the settings window so portal access is granted; they may be stored as portal-backed paths under `/run/user/.../doc/...`. | `["/home/user/Screenshots"]` |
| `internal_url` | The LAN IP/Hostname of your Immich instance. Used when local connectivity is detected. | `http://192.168.1.10:2283` |
| `external_url` | The WAN/Public URL (reverse proxy). Used when away from home. | `https://photos.mydomain.com` |
| `internal_url_enabled` | Toggle allowing the Daemon to attempt LAN connectivity. | `true` |
| `external_url_enabled` | Toggle allowing the Daemon to attempt WAN connectivity. | `true` |
| `run_on_startup` | Whether Mimick should register itself for automatic login startup. | `false` |
| `pause_on_metered_network` | Whether uploads should pause while the active network connection appears metered. | `false` |
| `pause_on_battery_power` | Whether uploads should pause while the system appears to be running on battery. | `false` |
| `library_view_enabled` | Whether the in-app library view opens instead of the settings window. | `true` |
| `color_scheme` | `system` follows the desktop's light or dark style; `light` or `dark` overrides it. | `"system"` |
| `detailed_logging` | Log Mimick's debug messages too, while diagnosing a problem. | `false` |
| `download_target_path` | Target folder for library downloads (chosen on first download). | `"/home/user/Pictures/Downloads"` |
| `library_preview_full_resolution` | Load full-resolution originals in the lightbox instead of previews. | `false` |
| `video_volume` | Lightbox video playback volume (0.0–1.0), saved when the lightbox closes. | `1.0` |
| `video_muted` | Whether lightbox video playback starts muted. | `false` |
| `raw_full_decode` | Decode high-resolution sensor data for RAW files instead of using fast embedded previews. | `false` |
| `raw_decode_cache_enabled` | Cache decoded RAW images on disk (applicable when `raw_full_decode` is true). | `false` |
| `show_unnamed_faces` | Show people with no assigned name in the Explore view. | `true` |
| `show_hidden_faces` | Include hidden people in the Explore view. | `false` |
| `background_sync_enabled` | Whether automatic background monitoring/upload discovery is enabled. | `false` |
| `notifications_enabled` | Whether desktop notifications are shown (sync summary, connectivity lost, etc.). | `true` |
| `startup_catchup_mode` | Default catch-up scanning strategy when background scan starts (`Full`, `RecentOnly`, `NewFilesOnly`). | `"Full"` |
| `upload_concurrency` | Number of parallel upload workers (1–10). | `3` |
| `quiet_hours_start` | Quiet-hours window start (local clock hour, 0-23). | `22` |
| `quiet_hours_end` | Quiet-hours window end (local clock hour, 0-23, exclusive). | `6` |

### `watch_paths` Object Form

When a watch path is stored as an object, these fields can appear:

| Key | Description |
| :--- | :--- |
| `path` | Absolute or portal-backed directory path being watched. |
| `album_id` | Optional cached Immich album ID. |
| `album_name` | Optional album name or user-entered target label. |
| `rules.ignore_hidden` | Skip any file inside a hidden path component such as `.cache` or `.stfolder`. |
| `rules.max_file_size_mb` | Optional maximum file size in megabytes. Files larger than this are skipped before queueing. |
| `rules.allowed_extensions` | Optional allowlist of extensions. Values are normalized case-insensitively and leading dots are ignored. |
| `rules.sync_method` | Selected synchronization direction (`Full`, `UploadOnly`, `DownloadOnly`). |
| `rules.startup_catchup_mode` | Override the global startup catch-up mode for this specific folder. |
| `rules.delete_folder_to_album` | Delete the local file when its corresponding remote asset is removed. |
| `rules.delete_album_to_folder` | Delete the remote asset when its corresponding local file is removed. |

### API Key Security & Required Permissions

When generating an API Key in the Immich Web UI (Account Settings → API Keys), you can restrict its permissions for least-privilege use. Mimick maps to Immich's permission scopes as follows.

**Base — required for any sync to work:**

| Permission | Why |
|---|---|
| `user.read` | Establish current user session and identity |
| `asset.upload` | Send media to the server |
| `asset.update` | Apply correct timezone metadata after upload |

**Optional — only required for the features you enable:**

| Feature | Additional permissions |
|---|---|
| Album-targeted watch folders | `album.read`, `album.create`, `albumAsset.create` |
| Server Stats Dialog (click server name in Settings) | `server.about`, `server.versionCheck`, `server.statistics`, `asset.statistics` |
| Library Footer Statistics (photo/video counts) | `asset.statistics` |
| Server About dialog (click server row in library sidebar) | `server.about`, `server.versionCheck` |
| Shared Albums (share your albums, change roles, remove people) | `album.read`, `albumUser.create`, `albumUser.update`, `albumUser.delete`, `user.read` |
| Shared Links (create, copy, edit, delete public links) | `sharedLink.read`, `sharedLink.create`, `sharedLink.update`, `sharedLink.delete` |
| Library / Explore view (browse photos inside Mimick) | `asset.read`, `asset.view`, `asset.download`, `person.read` |
| Edit info, set location, change dates, rate, or move to trash from the library | `asset.update`, `asset.delete` |
| Add or remove photos in albums from the library | `albumAsset.create`, `albumAsset.delete` |
| Leave albums shared with you | `albumUser.delete` |
| Delete albums | `album.delete` |
| Download albums as zip | `asset.download` |
| Map page | `map.read` |
| Trash view (restore, delete permanently, empty trash) | `asset.read`, `asset.delete` |
| Tags in the details pane and tag search | `tag.read`; adding/removing tags also needs `tag.asset`, and creating new tags `tag.create` |
| Archive (archive / unarchive from the library) | `asset.update` |
| People page (rename, favorite, hide, birthday, merge) | `person.read`, `person.update`, `person.merge`; photo counts in a person's header need `person.statistics` |
| Tags page (create, rename, recolor, delete tags) | `tag.read`, `tag.create`, `tag.update`, `tag.delete` |
| Folders view | `folder.read` |
| Partner sharing (add or remove partners) | `partner.read`, `partner.create`, `partner.delete`, `user.read` |
| Browse a partner's photos | `partner.read`, plus the Library / Explore view permissions |
| Show a partner's photos in Photos | `partner.update` |
| Rename albums, edit descriptions, set covers, and change album options | `album.update` |
| Likes and comments on shared albums | `activity.read`, `activity.statistics`; liking and commenting also need `activity.create`, and deleting `activity.delete` |
| Memories above Photos and Memories page | `memory.read`; marking a memory seen or saved needs `memory.update`, deleting needs `memory.delete`, and removing photos from one `memoryAsset.delete` |
| Stacks (view, make, change cover, unstack) | `stack.read`; changing stacks also needs `stack.create`, `stack.update`, and `stack.delete`. **Keep This, Trash Others** also needs `asset.delete`, and **Upload and Create Stack** `asset.upload` |
| Edit Photo (crop, rotate, flip, revert) | `asset.edit.get`, `asset.edit.create`, `asset.edit.delete` |
| Edit Photo saved as a copy (Straighten, Adjust, Filters, Redact) | `asset.download`, `asset.upload`, `stack.create`, `album.read`, `albumAsset.create` |
| Tag People (change, remove, or draw faces; cover photos) | `face.read`, `face.create`, `face.update`, `face.delete`; naming someone new needs `person.create`, and cover photos `person.update` |
| Duplicates page | `duplicate.read`, `duplicate.delete` |
| View Similar Photos | `asset.read` |
| Map Settings and an album's map | `map.read`; **Show on Map** for an album needs `album.read` |
| Place name under the pin in Set Location | `map.search` |
| Refresh Faces, Metadata, Thumbnails, or Video | `job.create` (your own photos only) |
| Add to several albums at once | `albumAsset.create` |
| Album counts on the Albums page | `album.statistics` |
| Camera and place lists in search filters | `asset.read` |
| People search on the People page | `person.read` |
| Shared link photos and QR codes | `sharedLink.read`; adding or taking out photos needs `sharedLink.update` |
| Account → Profile (picture and name) | `user.read`, `userProfileImage.read`; changing the name needs `user.update`, and changing or removing the picture `userProfileImage.update` or `userProfileImage.delete` |
| Account → Devices | `session.read`; signing one out needs `session.delete` |
| Account → API Keys | `apiKey.read`, `apiKey.delete`; creating a key needs `apiKey.create`, and **Rotate** needs `apiKey.rotate` (Immich 3.2 or newer) |
| Notifications inbox | `notification.read`; marking read needs `notification.update`, and dismissing `notification.delete` |
| Calendar on Explore | `user.read` |
| Counts and details in view headers | `asset.statistics`, `album.read`, `person.statistics` |
| Hide pages for features turned off in your account | `userPreference.read` (without it, every page stays visible) |
| Account → Preferences (edit feature toggles, memory duration, downloads) | `userPreference.read`, `userPreference.update` |
| Workflows page (list, create, edit, delete, share, run logs on v4+) | `workflow.read`; creating, editing, and deleting also need `workflow.create`, `workflow.update`, and `workflow.delete` |
| Shared People (v4+) and People Groups (v3.2+) | `person.read`, `person.update`, `user.read`, `clusterGroup.read`, `clusterGroup.leave`, `clusterGroup.admin`, `clusterGroupRequest.read`, `clusterGroupRequest.create`, `clusterGroupRequest.delete` |
| Asset Files in lightbox details (v4+) | `assetFile.read`; downloading needs `assetFile.download`, and deleting `assetFile.delete` |
| Server Management page under Utilities (admin only: Overview, Queues, Libraries, Backups, Users) | `server.storage`, `server.statistics`, `server.about`, `server.versionCheck`, `maintenance`, `notification.create`, `queue.read`, `queue.update`, `queueJob.delete`, `job.create`, `library.read`, `library.create`, `library.update`, `library.delete`, `databaseBackup.read`, `databaseBackup.download`, `databaseBackup.delete`, `adminUser.read`, `adminUser.create`, `adminUser.update`, `adminUser.delete` |
| **Sync Method** set to **Full** or **Download Only** (folder rules) | `asset.read`, `asset.download` |
| **Delete from Immich Too** (folder rules toggle) | `asset.delete` and `albumAsset.delete` (the latter is used when the same asset is referenced by another watch folder, so we just unlink instead of trashing) |
| **Delete from This Folder Too** (folder rules toggle) | No additional remote permissions — the album listing is already covered by `album.read`, the trash happens locally |

If you grant `all`, every feature works without further configuration. The granular list above is for users who prefer scoped keys.

The bulk-upload-check endpoint Mimick uses for pre-flight dedup is covered by `asset.upload` (same scope as the upload it replaces).

Common questions are answered in [Troubleshooting](Troubleshooting).
