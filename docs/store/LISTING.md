# Chrome Web Store

Texts and answers for the developer dashboard. Create the package with
`pwsh scripts/pack-extension.ps1`.

## Store listing

**Category:** Tools. **Language:** English.

**Description:**

> PassLocker fills in and saves your logins with the PassLocker app on your
> Windows PC.
>
> Click the icon on a login page, pick a login, done. Usernames, passwords and
> one-time codes are supported, and payment cards when you check out in a shop.
>
> TWO EXTRAS, BOTH OFF UNTIL YOU TURN THEM ON
> • A small PassLocker button right in the fields for logins and card numbers.
>   For new accounts it suggests a strong password
> • After you log in or sign up somewhere, PassLocker asks whether to save the
>   login or update the password. The browser itself then no longer asks
>
> REQUIRES THE FREE PASSLOCKER APP FOR WINDOWS
> The extension does not work on its own. Get the app at
> https://github.com/HW1312/PassLocker, then turn on "Allow the browser
> extension" in its settings.
>
> BUILT TO SEE AS LITTLE AS POSSIBLE
> • Works without access to all your websites: by default it only sees the page
>   on which you click it. Only the two extras need more, and the browser asks
>   you before you turn them on
> • No passwords or cards stored in the browser: they stay encrypted in the app
> • No account, no server, no analytics, no connection to the internet
> • Logins are only offered on the website they belong to, not on lookalikes
> • PassLocker asks you before a browser gets its first login
>
> OPEN SOURCE
> The extension and the app are free software under the GPL. The code in this
> extension is exactly the code on GitHub, neither minified nor bundled.

**Images:** `extension/icons/128.png` is the store icon and comes with the
package. `screenshot-1.png` to `screenshot-4.png` (1280×800) and `promo.png`
(440×280) are in this folder.

**Homepage:** https://github.com/HW1312/PassLocker
**Support:** https://github.com/HW1312/PassLocker/issues

## Privacy practices

**Single purpose:**

> Fills in and saves what the user keeps in the PassLocker app installed on the
> same PC: logins (username, password, one-time code) and payment cards.

**activeTab:**

> When the user clicks the icon, the extension needs the address of the current
> page to find the matching logins, and access to this page to fill in the one
> the user picks. activeTab limits this to that tab and that click, so no
> permanent access to websites is needed.

**scripting:**

> Runs the packaged file page.js in the current tab after the user clicked the
> icon. It finds the fields for logins and payment cards and fills in the login or
> card the user picked. If the
> user turned on "Show in login fields", it also registers the packaged files
> page.js and field.js, which show a small button in login and card number fields. If the user
> turned on "Offer to save logins", it registers page.js and submit.js, which
> notice a submitted login and show the question whether to save it.

**storage:**

> Remembers which of the two optional switches are on. The session storage, which
> is only in memory, holds a submitted login for at most 3 minutes until the user
> has answered whether to save it. It has to be there because the page usually
> changes after logging in. Nothing is synced.

**nativeMessaging:**

> The logins are stored encrypted in the PassLocker app for Windows, not in the
> browser. Native messaging is how the extension asks this app for the logins of
> the current website. Without it the extension has no function.

**privacy (optional):**

> Only requested together with the host permission when the user turns on "Offer
> to save logins". While that switch is on, the extension sets
> passwordSavingEnabled to false, so that the user is not asked twice whether to
> save the same login. It is reset when the switch is turned off or when the
> PassLocker app is not connected. No other privacy setting is read or changed.
> The explanation shown before says so.

**favicon (optional):**

> Requested together with the privacy permission, for the same switch. Shows the
> icon of the website next to the question whether to save the login, so that the
> user recognizes it. The icon comes from the browser and never leaves it.

**Host permission (optional, https://*/\*):**

> Only requested when the user turns on one of two switches in the popup, each
> after its own explanation. "Show in login fields" shows a small button in login
> and card number fields; a click on it opens the list of logins saved for this
> website or of the saved cards, or fills in a strong new password. "Offer to save logins" reads the username and
> password when the user submits a login form and asks whether to save them in
> the PassLocker app on the same PC. Login pages can be on any website, so the
> pattern cannot be narrower. The core function works without this permission.

**Remote code:** No, I am not using remote code.

**Data usage:** tick *Personally identifiable information* (usernames are often
email addresses), *Authentication information*, *Financial and payment information*
(the card the user picks is filled into the page) and *Web history* (the address of
the current page is passed to the local app, never off the PC). Tick all three
certifications. *Financial and payment information* is new in version 1.2.0.

**Privacy policy:**
https://github.com/HW1312/PassLocker/blob/main/docs/PRIVACY.md

## Test instructions

At most 500 characters. Leave username and password empty.

```
No account needed. Requires Windows 10/11.
1. Install the free app: https://github.com/HW1312/PassLocker/releases/latest
2. Open it, choose a master password (12+ characters), confirm the recovery key.
3. Add a password: website https://github.com, any username and password.
4. Settings: turn on "Allow the browser extension".
5. Open https://github.com/login, click the extension icon, agree.
6. Click "Allow" in PassLocker.
7. Click the icon again if the list is closed. Pick the login.
```
