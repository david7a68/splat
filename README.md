# Splat

Use Splat to prepare and run D&D 2024 encounters as a Dungeon Master.

## Start Splat

On Linux, install Nix and devenv. Open a terminal in this repository and run:

```sh
devenv shell -- cargo run --locked
```

## Set up a campaign

On **Welcome to Splat**, choose how to start.

- For a new local campaign, type a **Campaign name**, check the **Folder**
  and select **Create campaign**. You can use a folder in an Obsidian vault.
- For a campaign already on disk, select **Open an existing folder…**.
  Choose its folder to open it. If you type the path in **Folder** instead,
  select **Open campaign**.
- For a linked campaign, select **Connect to D&D Beyond…** and follow the
  [connection steps](docs/campaigns-and-party.md#dd-beyond-connection).
  In **Settings**, expand **Add from D&D Beyond**. Select **Add…** beside
  your campaign and choose a folder. Select **Create campaign** for a new
  campaign or **Open and link** to link an existing local campaign.

Use the campaign switcher at the top of the sidebar to select your campaign.

## Prepare and run a fight

1. In **Encounters**, select **New encounter**, add creatures to the roster and
   select **Save encounter**.
2. Select **Start fight**, enter or roll initiative, then select **Start round 1**.
3. Select **Next turn** to advance through the roster.

Open **Session** to write notes and plan fights. Press **Ctrl+P** to look up
creatures, rules and notes from any page.

## Find more instructions

- [User guide](docs/user-guide.md)
- [Work with Splat files in Obsidian](docs/obsidian-file-layouts.md)
