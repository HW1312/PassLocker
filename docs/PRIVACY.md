# Privacy policy

This policy covers the PassLocker browser extension and the PassLocker app for
Windows. Last changed on December 23, 2026.

**In short:** your logins stay on your PC. There is no account, no server, no
analytics and no advertising. The developer never receives any data.

## The browser extension

When you click its icon, press its keyboard shortcut or, if you turned this on,
click the button in a login field, the extension handles:

| Data | What for | Where it goes |
| --- | --- | --- |
| Address of the page you are on | Finding the logins for this website | To the PassLocker app on the same PC |
| Which login fields the page has | Asking the app only for what can be filled in | The kinds of fields (username, password, code) go to the app |
| Titles and usernames of matching logins | Showing you the list | From the app to the extension, gone when the list closes |
| The username, password or one-time code of the login you pick | Filling it into the page | From the app into the page you are on |

**Buttons in login fields** are off until you turn on "Show in login fields" and
the browser has asked for your permission. While they are on, the extension
looks for login fields on every https website you open. This happens inside the
page and is not recorded. The address of the page goes to the app only when you
click the button. You can turn this off again at any time.

The extension does not read what you type and keeps no history. The only things
it stores in the browser are that you have agreed to the explanation shown on
first use, and whether the buttons are on. It makes no connections to the
internet.

Once a login is filled in, the website receives it when you submit the form,
just as if you had typed it.

## The app

The app keeps your logins in an encrypted file on your PC. It connects to the
internet only to check for and download updates, and only if you allow the daily
check or start it yourself. It then contacts GitHub, which sees your IP address
but nothing from your vault. See
[GitHub's privacy statement](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement).

## Sharing and use

No data is sold, shared with others or used for advertising, for checking
creditworthiness or for anything other than filling in your logins. Nobody can
read your data, including the developer.

The use of information received from Google APIs will adhere to the
[Chrome Web Store User Data Policy](https://developer.chrome.com/docs/webstore/program-policies/user-data-faq),
including the Limited Use requirements.

## Deleting your data

Remove the extension in the browser to delete everything it stored. Your vault
is in `%APPDATA%\PassLocker`; delete this folder to delete your logins.

## Questions and changes

Ask questions in the
[issues on GitHub](https://github.com/HW1312/PassLocker/issues), without any
personal data. Changes to this policy appear in this file and in its
[history](https://github.com/HW1312/PassLocker/commits/main/docs/PRIVACY.md).
