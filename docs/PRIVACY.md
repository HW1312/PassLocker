# Privacy policy

This policy covers the PassLocker browser extension and the PassLocker app for
Windows. Last changed on December 30, 2026.

**In short:** your logins and cards stay on your PC. There is no account, no server, no
analytics and no advertising. The developer never receives any data.

## The browser extension

When you click its icon, press its keyboard shortcut or, if you turned this on,
click the button in a login field, the extension handles:

| Data | What for | Where it goes |
| --- | --- | --- |
| Address of the page you are on | Finding the logins for this website. Cards are only offered on encrypted pages | To the PassLocker app on the same PC |
| Which fields for logins and payment cards the page has | Asking the app only for what can be filled in | The kinds of fields (such as username, password or card number) go to the app |
| Titles and usernames of matching logins | Showing you the list | From the app to the extension, gone when the list closes |
| Only if the page asks for a card: titles, last four digits and expiry dates of your cards | Showing you the list | From the app to the extension, gone when the list closes |
| The username, password or one-time code of the login you pick | Filling it into the page | From the app into the page you are on |
| The number, name, expiry date and security code of the card you pick | Filling it into the page | From the app into the page you are on. The extension does not keep it |
| A new password, if you ask for one | Filling it into the page | From the app into the page you are on; the app keeps the last 20 until you save or clear them |
| Only if you turned on "Offer to save logins": the username and password you submit | Asking whether to save them | To the PassLocker app on the same PC, see below |

**Buttons in login fields** are off until you turn on "Show in login fields" and
the browser has asked for your permission. While they are on, the extension
looks for login and card number fields on every https website you open. This happens inside the
page and is not recorded. The address of the page goes to the app only when you
click the button. You can turn this off again at any time.

**Offering to save logins** is a separate switch, "Offer to save logins", and is
off until you turn it on. While it is on, the extension reads the username and
password at the moment you submit a login form on an https website. If the login
seems to have worked, it passes the address, username and password to the app,
which compares them with your vault. Only if you click "Save" or "Update" are
they stored, encrypted, in your vault. Until then they are only in the memory of
the browser, never on the drive, and are discarded when you answer, when you
close the tab or after 3 minutes. This does not happen in incognito windows. So
that you are not asked twice, the extension turns off the browser's own offer to
save passwords while the switch is on. Turning off the switch or removing the
extension brings it back. The website's icon next to the question comes from the
browser itself and is not downloaded. If you choose "Never on this website", the
app remembers the name of the website in your vault.

If you unlock PassLocker from the list, the extension asks the app for up to 2
minutes whether it is ready, and then shows the list again. For this it keeps the
address of the page in memory.

With every question the extension tells the app its own version number, so that
the app can say when the extension is out of date.

While that switch is off, the extension does not read what you type. It keeps no
history. The only things it stores in the browser are that you have agreed to
the explanation shown on first use and which of the two switches are on. If you
dismiss the question while PassLocker is locked or closed, it also remembers the
name of that website until you close the browser. It makes no connections to the
internet.

Once a login or a card is filled in, the website receives it when you submit the
form, just as if you had typed it.

## The app

The app keeps your logins and cards in an encrypted file on your PC. If a login
has a one-time code, the app copies it after filling in the password and clears
it after 30 seconds. You can turn this off. When you scan a QR code from the
screen, the app reads the picture of your screens once, on your PC, and does not
keep it. The password check also runs on your PC only.

The app connects to the
internet only to check for and download updates, and only if you allow the daily
check or start it yourself. It then contacts GitHub, which sees your IP address
but nothing from your vault. See
[GitHub's privacy statement](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement).

## Sharing and use

No data is sold, shared with others or used for advertising, for checking
creditworthiness or for anything other than filling in and saving your logins and
cards. Nobody can read your data, including the developer.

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
