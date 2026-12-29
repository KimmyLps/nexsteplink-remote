# Answers for the Store submission

Drafts to paste into Partner Center.

## Why the app needs `runFullTrust`

> Nex Remote is a desktop app (Win32, built with Tauri) for managing servers over SSH and SFTP. It
> needs full trust to open a local PowerShell terminal through the Windows pseudo console, to read
> the SSH key files the user picks, to transfer files between folders the user picks and their
> servers, and to keep passwords in Windows Credential Manager. It does not ask for administrator
> rights, install drivers or services, or start with Windows.

## Notes for certification

> No account is needed. To try the app without a server, open the local terminal. To try SSH and
> SFTP, add any SSH server and confirm its host key when asked.

If the testers ask for a server, give them a temporary account on a machine made for that purpose.

## Also needed

- A public web address for the privacy policy. The draft is below.
- The age rating questionnaire. The app has no content of its own, no chat, no purchases and no ads.
  It connects to servers that the user enters.
- At least one screenshot, PNG, 1366 × 768 or larger, without real server names.
- A description in English and in Thai, because the package declares both languages.

## Privacy policy (draft)

Fill in the date and the contact address, and have the publisher read it before it goes online.

> **Nex Remote privacy policy**
>
> Last updated: [date]
>
> Nex Remote does not collect, send or sell information about you. It has no account, no
> advertising and no usage tracking.
>
> **What stays on your computer.** The list of servers, groups, tags, command snippets, settings and
> trusted host keys is kept in a database on your computer. Passwords and key passphrases that you
> choose to save are kept in the credential store of your operating system, not in that database.
> Nex Remote reads the SSH key files you choose, and does not copy them.
>
> **What is sent.** Nex Remote connects only to the servers you add. What you type, the files you
> transfer and your sign-in details go to those servers over an encrypted connection.
>
> **Microsoft.** On Windows the window is drawn by Microsoft Edge WebView2, and the app comes from the
> Microsoft Store. The app asks the Store on your computer whether a newer version is available. Microsoft's own privacy statement covers both.
>
> **Deleting your information.** Delete servers in the app, or uninstall it. Saved passwords can also
> be removed in Windows Credential Manager.
>
> **Contact.** [email address or web page]
