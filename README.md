<p align="center">
  <img src="docs/images/banner.png" alt="PassLocker, an offline password manager for Windows" width="100%">
</p>

<p align="center">
  <a href="https://github.com/HW1312/PassLocker/releases/latest"><img src="https://img.shields.io/github/v/release/HW1312/PassLocker?label=download&color=2F6BE6" alt="Latest release"></a>
  <a href="https://chromewebstore.google.com/detail/passlocker/kahpjfnhgneofpgjlnpficcgdgefcncd"><img src="https://img.shields.io/chrome-web-store/v/kahpjfnhgneofpgjlnpficcgdgefcncd?label=chrome%20extension&color=2F6BE6" alt="Chrome Web Store"></a>
  <a href="https://github.com/HW1312/PassLocker/actions/workflows/ci.yml"><img src="https://github.com/HW1312/PassLocker/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/HW1312/PassLocker?color=2F6BE6" alt="License"></a>
</p>

# PassLocker

A password manager for Windows that works offline. No account, no server, no
telemetry. The only connection it can make is the optional check for updates.
Written in Rust, with a user interface built on
[GPUI](https://gpui.rs).

**[Download for Windows](https://github.com/HW1312/PassLocker/releases/latest)** ·
**[Get the browser extension](https://chromewebstore.google.com/detail/passlocker/kahpjfnhgneofpgjlnpficcgdgefcncd)**

> **Not independently audited.** PassLocker uses well-established crypto
> libraries (RustCrypto), but nobody independent has reviewed how they are put
> together. If that matters to you, use Bitwarden or KeePassXC.

<p align="center">
  <img src="docs/images/unlock.gif" alt="Unlocking PassLocker: the dial turns with every key, then the vault opens" width="560">
</p>

| Passwords | Authenticator |
| --- | --- |
| ![Passwords in a list, favorites first, with the details beside it](docs/images/passwords.png) | ![One-time codes with a bar for the time left](docs/images/authenticator.png) |
| **Secrets** | **Generator** |
| ![API keys and server logins in groups, with the fields of a database](docs/images/secrets.png) | ![Generator for passwords and passphrases](docs/images/generator.png) |
| **Password check** | **Cards in the browser** |
| ![Passwords that are easy to guess or used more than once](docs/images/check.png) | ![Picking a payment card right in the card number field](docs/images/card.png) |

All accounts in the pictures are made up.

## Features

- Passwords with email/username, website, note, and a trash. One login can have
  several websites, such as amazon.de and amazon.com
- Password check: shows which passwords are easy to guess or used more than
  once, and logins that look saved twice because of a typo, completely offline
- Select several entries to move, favorite, delete or restore them together:
  with the button next to the search, `Ctrl`+click or `Shift`+click
- Favorites: pinned entries come first in the list and in the quick search
- Payment cards, Wi-Fi, ID documents and secure notes
- Files up to 5 MB, encrypted together with the entry they belong to
- Authenticator with all one-time codes (TOTP) in one place, from a secret, an
  `otpauth://` link or a QR code from the screen, the clipboard or an image,
  including exports from Google Authenticator
- Secrets for developers: API keys, tokens, OAuth clients, SSH keys, `.env`
  files, database and server logins, recovery codes, plus your own fields.
  Sort them into groups such as “GitHub” or “Project 1”, and those into
  environments such as production and staging
- Shortcuts in the window: `Ctrl+1` to `Ctrl+7` open the pages, `Ctrl+K`
  searches everything, `Ctrl+N` adds an entry and `Ctrl+L` locks
- Quick search: press `Ctrl+Shift+Space` anywhere in Windows, type a few letters
  and press Enter to copy the password. `Ctrl+Shift+Enter` types username and
  password into the program you came from, without the clipboard. You can change
  the shortcut or turn it off
- If a login has a one-time code, it is copied after the password was filled or
  typed in, so that `Ctrl+V` is enough. You can turn this off
- Generator for passwords and passphrases
- The last 10 passwords of an entry stay available after you change it
- Import from Chrome, Edge and Brave: PassLocker lists all browser profiles,
  opens the one you pick and imports the export as soon as it is saved.
  Duplicates are detected, and entries are grouped by profile
- Import from CSV files of other password managers such as Bitwarden and
  KeePassXC, one-time codes included
- Website icons without a download: they come from the local icon stores of
  Chrome, Edge and Brave
- Browser extension for Chrome, Edge and Brave that fills in logins, one-time
  codes and payment cards, suggests strong passwords and offers to save new logins, see below
- Recovery key and the last 10 backups, all encrypted
- Stays next to the clock when you close the window. Right-click the icon to
  lock or quit. If you like, it starts there together with Windows
- Updates from GitHub, installed with one click. The daily check is off
  until you allow it

Not included yet: a mobile app, sync.

## Installing

Download `PassLocker-Setup.exe` from the
[latest release](https://github.com/HW1312/PassLocker/releases/latest) and open
it. Windows may warn about an unknown publisher, because the file has no paid
certificate from Microsoft's program; you can check it yourself, see below.

PassLocker is installed to `C:\Program Files\PassLocker` and added to the start
menu. You can remove it in the Windows settings under "Installed apps". Both ask
for admin rights: that way, malware without admin rights cannot replace the app
with a fake. Your vault is never touched.

Every release is built by GitHub Actions from the public source code. You can
check that yourself with the [GitHub CLI](https://cli.github.com):

```powershell
gh attestation verify PassLocker-Setup.exe --repo HW1312/PassLocker
```

## Browser extension

Get it from the
[Chrome Web Store](https://chromewebstore.google.com/detail/passlocker/kahpjfnhgneofpgjlnpficcgdgefcncd).
Edge and Brave can install it from there too. Then turn on "Allow the browser
extension" in the settings of the app.

<p align="center">
  <img src="docs/images/extension.png" alt="Choosing an account right in the login field of a website" width="620">
</p>

It fills in logins and payment cards on the page you are on: click its icon or
press `Ctrl+Shift+L`, then pick a login or a card. If PassLocker is locked,
unlock it and the list comes back by itself.

- It cannot see your websites in general, only the page on which you click it.
- If you turn on "Show in login fields" in its popup, a small button appears
  right in the fields. For a new account it suggests a strong password. Only then
  does the browser ask to give it access to all https websites.
- If you turn on "Offer to save logins", it asks after you log in or sign up
  whether to save the login or update the password. For this it reads the
  username and password you submit. The browser's own question is turned off
  while this is on.
- Nothing is filled in without your click, and a page cannot read the list or
  cover it up to steal a click.
- It stores no logins on the drive. It asks the running app, which has to be unlocked.
- The app decides which logins belong to a website: only those of the same
  domain, and on unencrypted `http://` pages only logins saved for them.
- Cards are only offered on encrypted pages with a field for the card number.
  Many shops ask for the card in a protected frame of a payment service. Nothing
  can be filled in there, but you can copy the number and the security code.
- The first time after a browser start, PassLocker asks whether this browser may
  fill in logins. You can allow it for good, if it is installed in a folder only
  admins can change.

What it does with data is described in the [privacy policy](docs/PRIVACY.md).
The code is in [extension](extension). To try out changes, remove the version from
the store, open `chrome://extensions`, turn on "Developer mode" and load that
folder with "Load unpacked".

## Updates

After unlocking for the first time, PassLocker asks whether it may check for
updates once a day. It then asks GitHub for the latest version; GitHub sees your
IP address, but nothing from your vault. You can also check by hand in the
settings.

Nothing is installed without your click. The part with admin rights gets the
checksum of the newest version directly from GitHub over an encrypted
connection, installs only that exact file and never goes back to an older
version. If the new version does not start, the old one is restored. There is no
separate signature, so updates are as trustworthy as this GitHub account.

## Building

You need Rust (the version is set in `rust-toolchain.toml`) and the Visual
Studio C++ build tools.

```powershell
cargo test --workspace
cargo build --release -p passlocker
.\target\release\passlocker.exe
```

To install your own build: `.\target\release\passlocker.exe --setup`

To try things out with a separate vault: `passlocker.exe --data-dir C:\path`.

The `ui-driver` feature makes the app remote-controllable and is only meant for
UI tests. Never enable it in a build you actually use.

## What PassLocker protects against

- **Someone has your vault file** (theft, cloud backup, old drive): everything
  is encrypted, including websites and usernames. Each guess costs 256 MiB of
  memory. How well that holds up depends on your master password.
- **Someone modifies the file:** this is detected and the file does not open.
- **Crash or power loss while saving:** the previous state stays valid.
- **Unattended PC:** locks after 5 minutes without input (adjustable from 1 to
  60) and together with Windows, also while the window is closed and only the
  icon next to the clock is left.
- **Simple stealers:** other programs without admin rights cannot read
  PassLocker's memory, and the window does not show up in screenshots or screen
  sharing (can be turned off in the settings). Once installed, the program sits
  in a folder only admins can change.
- **Typing into the wrong window:** “type in” stops as soon as another window
  comes to the front, and never presses Enter for you.
- **Clipboard:** copied secrets stay out of the Windows history (Win+V) and are
  cleared after 30 seconds.

## What it does not protect against

- **Targeted malware on your PC.** It can record the master password while you
  type it, read the clipboard or show you a fake window. With admin rights it
  can also get at the memory. While the browser extension is allowed, it could
  pose as your browser or take over the browser itself and ask for logins and
  cards. If you always allow a browser, PassLocker does not ask you about it
  again, so you would not notice either.
- **Traces in memory.** Keys and secrets are wiped, but text in input fields and
  on the screen is not reliably removed. The same goes for the password check.
- **Older copies.** Putting back an old vault file is not detected. Old backups
  can still be opened with the password used at the time.
- **Losing both the master password and the recovery key.** Your data is gone
  then, there is no back door.
- **Phishing without the extension.** The extension offers nothing on lookalike
  websites. If you copy and paste instead, only you check the address.

Keeping passwords and OTP codes in the same vault is convenient, but it almost
turns two factors back into one. Better keep the OTP for your email account
somewhere else.

## Why the browser export is necessary

Chrome, Edge and Brave encrypt their passwords so that only the browser itself
can read them. PassLocker does not work around that, because this is exactly
what password stealers do. It only reads the names of the profiles. The export
is an unencrypted file; PassLocker deletes it after the import. On an SSD the
content may still be recoverable for a while.

## Files

The vault is stored in `%APPDATA%\PassLocker\vault.plk`, with backups next to it
in `backups`. The format is described in [docs/FORMAT.md](docs/FORMAT.md). If you
allow screenshots, an empty file named `screenshots-allowed` appears there, so
that the unlock screen knows about it before the vault is open. For the same
reason, `quick-search` holds the shortcut if you change it.
`view` remembers how wide the sidebar is, which lists are closed, the order of
the entries and the design you chose.

## Security issues

Please do not open a public issue, see [SECURITY.md](SECURITY.md).

## License

GPL-3.0-or-later, see [LICENSE](LICENSE). Third-party components are listed in
[THIRD-PARTY.md](THIRD-PARTY.md).
