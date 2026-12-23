# Chrome Web Store

Texts and answers for the developer dashboard. Create the package with
`pwsh scripts/pack-extension.ps1`.

## Store listing

**Category:** Tools. **Language:** English.

**Description:**

> PassLocker fills in your logins from the PassLocker app on your Windows PC.
>
> Click the icon on a login page, pick a login, done. Usernames, passwords and
> one-time codes are supported. If you like, a small PassLocker button
> appears right in the login fields.
>
> REQUIRES THE FREE PASSLOCKER APP FOR WINDOWS
> The extension does not work on its own. Get the app at
> https://github.com/HW1312/PassLocker, then turn on "Allow the browser
> extension" in its settings.
>
> BUILT TO SEE AS LITTLE AS POSSIBLE
> • Works without access to all your websites: by default it only sees the page
>   on which you click it. Only the buttons in login fields need more,
>   and the browser asks you before you turn them on
> • No passwords stored in the browser: they stay encrypted in the app
> • No account, no server, no analytics, no connection to the internet
> • Logins are only offered on the website they belong to, not on lookalikes
> • PassLocker asks you before a browser gets its first login
>
> OPEN SOURCE
> The extension and the app are free software under the GPL. The code in this
> extension is exactly the code on GitHub, neither minified nor bundled.

**Images:** `extension/icons/128.png` is the store icon and comes with the
package. `screenshot-1.png`, `screenshot-2.png` (1280×800) and `promo.png`
(440×280) are in this folder.

**Homepage:** https://github.com/HW1312/PassLocker
**Support:** https://github.com/HW1312/PassLocker/issues

## Privacy practices

**Single purpose:**

> Fills in logins (username, password, one-time code) from the PassLocker app
> installed on the same PC into the page on which the user clicks the extension.

**activeTab:**

> When the user clicks the icon, the extension needs the address of the current
> page to find the matching logins, and access to this page to fill in the one
> the user picks. activeTab limits this to that tab and that click, so no
> permanent access to websites is needed.

**scripting:**

> Runs the packaged file page.js in the current tab after the user clicked the
> icon. It finds the login fields and fills in the login the user picked.

**nativeMessaging:**

> The logins are stored encrypted in the PassLocker app for Windows, not in the
> browser. Native messaging is how the extension asks this app for the logins of
> the current website. Without it the extension has no function.

**Host permission (optional, https://*/\*):**

> Only requested when the user turns on "Show in login fields" in the popup. The
> extension then shows a small button in login fields. A click on it opens the
> list of logins saved for this website, right below the field. Login pages can
> be on any website, so the pattern cannot be narrower. The content script only
> looks for login fields and shows the button and the list. It does not read what
> is typed. The core function works without this permission.

**Remote code:** No, I am not using remote code.

**Data usage:** tick *Authentication information* and *Web history* (the address
of the current page is passed to the local app, never off the PC). Tick all
three certifications.

**Privacy policy:**
https://github.com/HW1312/PassLocker/blob/main/docs/PRIVACY.md

## Test instructions

> The extension needs the free, open-source PassLocker app on Windows 10 or 11.
> No account is needed.
>
> 1. Download PassLocker-Setup.exe from
>    https://github.com/HW1312/PassLocker/releases/latest and install it.
>    Windows may show "unknown publisher"; choose "More info", "Run anyway".
> 2. Start PassLocker, choose any master password with at least 12 characters
>    and confirm the recovery key.
> 3. Click "Add password". Title: Test, website: https://github.com, username:
>    reviewer, password: anything. Save.
> 4. Open "Settings" and turn on "Allow the browser extension".
> 5. Open https://github.com/login in Chrome and click the PassLocker icon.
>    Agree to the explanation.
> 6. PassLocker asks whether Chrome may fill in logins. Click "Allow".
> 7. Click the icon again and pick "Test". Username and password are filled in.
>
> 8. Optional: open the popup, turn on "Show in login fields" and confirm. The
>    login fields now show a button that opens the same list.
>
> Without the app, the extension explains what is missing and links to it.
