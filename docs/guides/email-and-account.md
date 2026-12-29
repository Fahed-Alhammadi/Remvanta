# Your account, other people and email

## Your name and picture

On the web page choose your name at the bottom left. **Account** has your first and last name, your email address and a picture. The page
shows the two names together, and the first letters until you add a picture. Any PNG, JPEG or WebP works: the middle of it is cut out and made small in your
browser, before it goes to your server. When the page says that something in front of your server refused it, look at the firewall of your reverse proxy. Everyone who is signed in to your server can see it.

You can sign in with your email address instead of the username. Changing the address asks you to confirm that it is you, because a link for a new password
goes there.

## Other people

Owners and admins open **Users**. It is hidden while you are the only one: **Show groups and users** in Settings brings it back.

**Invite somebody.** Choose **Invite user** and type a username. How the person gets in:

1. The server gives you a private link. Copy it and send it yourself, for example in a chat. With a [mail server](#email) and the person's address the server can send it for you.
2. The person opens the link, sees their username and chooses a password.
3. They sign in with that username, or their email address, and the password. Owners and admins then set up a second step.

The link works once, for 24 hours, and is shown only once. Add a technician or viewer to a group, or they see no computers.

**Change somebody.** Each person has **Edit** (name, email address, role) and a menu:

| In the menu | What it does |
|---|---|
| New invitation link | For somebody who has not accepted yet. The link before it stops working |
| New password link | For somebody who forgot the password. The old one works until they use the link. Their second step stays |
| Disable account | They are signed out and cannot sign in until you enable it again |
| Delete user | For good. Computers stay added. Past sessions and the audit log keep the username, which you can give to somebody else |

Every open link of a person ends when their address or role changes, or when the account is disabled. Make a new one afterwards.

Somebody lost the second step? Delete the account, invite them again, and add them to their groups again. Making somebody an owner removes their password, passkeys and second step, and you give them a new invitation link. Only an owner can change another owner, and the last owner cannot be deleted. You change your
own name, address and password on the Account page.

## Email

Without a mail server Remvanta sends no email, and everything works. With one it sends three things: a test, invitations, and a link when somebody
forgot the password. Nothing about your computers or sessions is ever sent.

Open **Settings**, **Email**:

| Field | What to type |
|---|---|
| Mail server (SMTP) | The name your mail service gives, such as `smtp.example.com`. Saving it empty turns email off and forgets the rest |
| Encryption and port | STARTTLS on port 587 is usual. Some services want TLS from the start, on port 465 |
| Username and password | Often your whole address, and an app password that you make in your mail service's settings |
| Sender's name | What people see as the sender, such as `Remvanta`. It can stay empty |
| Sender's address | An address your mail service lets you send from |
| Address of this server | What you type in a browser to open Remvanta. Links in emails begin with it |

Save, then choose **Send a test**. It goes to the address on your Account page. When it fails, the page says what the mail server answered.

- The password is stored encrypted with your server's own key and never shown again. When you change the mail server, the port, the encryption or the username, type
  it again.
- A password is never sent over a connection without encryption, and the mail server's certificate must be valid.

## Forgot your password

With email on, the sign-in page has **Forgot your password?** Type your username or email address and open the link in the email. It works once, for 30
minutes. Setting the new password signs you out everywhere and ends your open sessions.

Your second step stays as it is, so nobody gets into your account with the email alone. Without email, an owner or admin can give you a [new password link](#other-people). Lost the second step as well, and you are the owner? Then use the server itself: see
[If you lost the password](updating-and-backup.md#if-you-lost-the-password).

The page gives the same answer for every name, so it does not tell who has an account.
