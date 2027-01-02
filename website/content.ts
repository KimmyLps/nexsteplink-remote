import docker from "./images/docker.webp";
import files from "./images/files.webp";
import monitor from "./images/monitor.webp";
import servers from "./images/servers.webp";
import terminals from "./images/terminals.webp";
import rancher from "./images/rancher.webp";

export const tour = [
  {
    title: "Every server in its place",
    text: "Nested groups, tags and environments, with the last 30 days of connections beside each one. Bring your list in from ~/.ssh/config or MobaXterm.",
    image: servers,
    alt: "The server list with groups, tags, environments and the details of one server",
  },
  {
    title: "Know which machine you're typing on",
    text: "Production is striped and filled, from the list to the tab to the prompt. Split a tab up to four ways, and see the time and result of every command.",
    image: terminals,
    alt: "Three terminals side by side: a production web server, a staging API and a production database",
  },
  {
    title: "See trouble while it's small",
    text: "CPU, memory, disk, network and processes, live. Readings come over the SSH connection you already have, so nothing is installed on the server.",
    image: monitor,
    alt: "CPU, memory, network, disk and process charts of one server",
  },
  {
    title: "Look inside Docker",
    text: "Containers grouped by Compose project, with health, usage, ports and recent log. Start, stop and restart from the same place.",
    image: docker,
    alt: "Docker containers grouped by Compose project, with the details and log of one container",
  },
  {
    title: "Move files both ways",
    text: "Your computer on one side, the server on the other. The queue pauses, resumes and asks before it overwrites.",
    image: files,
    alt: "Local and remote files side by side above the transfer queue",
  },
  {
    title: "Every version in Rancher",
    text: "Workloads by namespace, with the version each one runs, its pods and its log. Change a version, go back to an earlier one or open a shell in any pod.",
    image: rancher,
    alt: "Rancher workloads by namespace, with the version, pods and earlier versions of one workload",
  },
];

export const everything: [string, string[]][] = [
  ["Terminals", ["SSH and local shells in tabs and splits", "One command to several servers", "Twelve themes and four prompt styles", "Work that survives a dropped connection, with tmux", "Commands that run on connecting", "Snippets"]],
  ["Connections", ["Jump servers, each checked on its own", "WireGuard, OpenVPN and FortiGate", "Saved SSH tunnels that turn on with a switch or with the app", "Import from ~/.ssh/config and MobaXterm"]],
  ["Files", ["SFTP with a transfer queue", "One-way folder sync that shows differences first", "Edit on the server, see the changes, keep ten versions", "nginx settings tested before a reload"]],
  ["Releases", ["Build, push and change the version in Rancher", "Several apps in one round", "Any number of environments per app", "Config of two environments side by side, secrets hidden", "A way back to the version before"]],
  ["Watching", ["Live charts for Linux servers", "Docker containers, images, volumes and networks", "Logs from many servers, containers and pods on one page", "A shell in any pod, through Rancher", "Alerts on the desktop and in LINE, Teams, Slack, Discord and Telegram"]],
  ["The app", ["Dark and light", "English and Thai", "Keyboard palette for every server and action", "One encrypted file to move computers"]],
];
