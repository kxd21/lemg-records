# Setting up Dropbox (one person, once)

Everyone else only presses **Connect Dropbox** and **Allow**. They never see a key.

1. Sign in to Dropbox with an LEMG account and open the [App Console](https://www.dropbox.com/developers/apps). Use the app that's already there for LEMG Records, or press **Create app** and choose **Scoped access**, then **Full Dropbox**.
2. **Permissions** tab: turn on these six, then press **Submit**.
   - `account_info.read`
   - `files.metadata.read`
   - `files.content.read`
   - `files.content.write`
   - `sharing.read`
   - `sharing.write`
3. **Settings** tab, **Redirect URIs**: add `http://127.0.0.1:53682/oauth` exactly as written.
4. **Settings** tab, **Development users**: press **Enable additional users**. Until then only the person who made the app can connect.
5. Copy the **App key**. Leave the App secret alone: this app never asks for it, and it should never be typed into the app or put in this repository.
6. Give the app the key, one of two ways:
   - For everyone: on GitHub, **Settings → Secrets and variables → Actions → Variables**, add `LEMG_DROPBOX_APP_KEY`, then run the **Mac app** workflow again. Builds from then on have it inside.
   - On one Mac: paste it in the app under **Settings → Set up the Dropbox app**.

An app key only names the app to Dropbox. It opens nothing without a person signing in and pressing Allow.

## What the app expects to find

A top-level Dropbox folder named `LEMG - Event Records` that each person can edit. If someone can't see it, the app says so and uploads nothing.

If LEMG's Dropbox only allows links for team members, a client can't open one. The app says so when it happens. A Dropbox admin changes that in the sharing settings.
