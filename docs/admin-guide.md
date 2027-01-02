# Practice Admin guide

A Practice Admin sets Panic Button up, adds and removes computers, runs test alarms and keeps an eye on whether every computer can raise and receive alarms. You do this from the Admin tab in the Panic Button window. To open the window, click the Panic Button icon by the clock and choose Open Panic Button.

Have at least two admins, on two different computers, so one lost or broken computer does not lock you out. The Admin tab reminds you if there is only one.

## Setting up the practice

Do this once, on the computer of the person who will be the first admin.

1. In the Panic Button window, choose Set up a new practice.
2. Enter the practice name, a name for this computer (for example "Practice Manager's PC"), and a recovery passphrase of at least 12 characters. Several words that have nothing to do with the practice make a good one; the meter under the box says how easy it looks to guess.
3. Choose where to save the recovery kit, then click Create practice. This takes a few seconds.
4. Choose this computer's room, and try the practice hold. It does not alert anyone.

Print [Calling for help](staff-guide.md) for each room. It fits on one A4 page.

### The recovery kit

The recovery kit is a file. With its passphrase, it can make any computer in the practice an admin. You need it if every admin computer is lost or broken, and there is no other way back in.

Copy the kit to a USB stick and keep it somewhere locked, such as the practice safe. Keep the passphrase separately, for example in the practice's password manager or a sealed envelope held by a partner. Delete the copy on the computer once it is safe. Anyone with both the kit and the passphrase can take control of your practice's Panic Button, so treat them like the keys to the building.

## Adding computers

1. On the Admin tab, under Add a computer, give the code a label (for example "Reception PCs") and choose how many days it stays valid.
2. Click Create code, then Copy.
3. On the new computer, install Panic Button, choose Join an existing practice and paste the code.
4. Choose the room the computer is in.

One code works for as many computers as you like until it expires. Anyone who has the code can add a computer to your practice, so send it in a way only staff can see, and choose a short expiry. The Enrolment codes list shows which computers joined with each code, including former members.

If a code may have got out, click Revoke next to it. Choose Revoke to stop new computers joining and keep existing members. If someone may already have misused the code, choose Leaked instead. Computers that rely on the code lose access. Add trusted computers back with a new code.

**Admin computers keep their separate access.** Check the computer list and remove any computer you do not recognise, including any made an admin.

### Adding one computer without a code

If you are adding one computer and both are on the practice network, you do not need a code:

1. On the new computer, the welcome screen says Panic Button is running on other computers on this network. Click Ask to join. (If it does not say so, choose Join an existing practice, then Ask a Practice Admin to approve this computer.) It shows a six-digit code.
2. On your computer, the Admin tab shows the new computer under Waiting to join. Check the code matches the one on its screen, then click Approve. If the codes differ, click Reject.
3. On the new computer, click Join and choose the room.

## Rooms and names

The room is what colleagues see in the alert, so make sure it matches the sign on the door. On the Admin tab, click Edit next to a computer to change its name or room. The change reaches the computer the next time it is on.

Open the Panic Button menu by the clock to check this computer's room. If it says "Room: not set", colleagues will have no room name in the alert. Select the room to open Settings, enter the name on the door and click **Save room**.

The room is read-only if your IT provider set it or the computer has no valid practice membership. If the room is wrong and you cannot change it, contact your Practice Admin or IT provider.

## Removing a computer

On the Admin tab, click Remove next to the computer, then Remove again to confirm. It stops sending and receiving alarms straight away. Do this when a computer is lost, stolen, sold or scrapped. To bring a removed computer back, your IT provider has to reset Panic Button on it, and then you add it again with a new code.

If a Practice Admin's computer was stolen, or someone misused it, choose Compromised instead of Remove. That also removes every computer it added to the practice, because whoever has it could have added computers of their own. Add the genuine ones again with a new code.

## Making another admin

Click Make admin next to a computer, then Make admin again. That computer can then do everything on the Admin tab.

## Test alarms

A test alarm goes to every computer, which shows "Test alarm received - no action needed" without the alarm sound. Click Run a test alarm now on the Admin tab. After a minute, the report under Test alarms shows how many computers answered. Click Copy as CSV for the full list, for example to paste into a spreadsheet.

To run one every week, open Practice settings, choose a day and time under Weekly test alarm, choose a computer to run it from, and click Save practice settings. Choose a computer that is always on at that time. If it is off, the report says the test did not run.

## Checking every computer is working

The Devices list on the Admin tab shows each computer's status and when it was last heard. Click Needs attention to see only the ones with a problem.

The list shows the last version of Panic Button each computer reported. **Needs attention** includes computers marked "Different version", even when their connection is green. This can happen during an update. Check for updates on all computers, including yours, or ask your IT provider to do so.

"Version unknown" means no version is available, for example after you restart Panic Button or when a computer has been offline for more than a week. It does not mean the versions differ.

| Message | What it means | What to do |
|---|---|---|
| No other devices reachable | This computer cannot reach any other. Its alarms will not get through. | Check it is on the practice network. If it is on Wi-Fi, try a cable. If it persists, ask your IT provider whether the network blocks Panic Button (port 47474). |
| Only reachable via relay | It can only reach others through the relay server. Alarms still get through. | Usually fine for laptops on Wi-Fi. For a desktop, ask your IT provider. |
| Relay unreachable | The relay server is set up but cannot be reached. | Ask whoever runs the relay. |
| Sound is muted on this computer | Alarms will be silent here. | Turn the sound on. |
| No speakers or headphones found | Alarms will be silent here. | Plug in speakers or headphones. |
| Waiting for the new practice key | The computer was off when someone was removed, and has not caught up yet. | Leave it on and connected. It usually clears within a minute. If it does not, tell your IT provider. |
| This computer has been removed from the practice | Someone removed it. | If that was a mistake, ask your IT provider to reset Panic Button on it, then add it again with a new code. |

## Practice settings

Practice settings apply to every computer, unless your IT provider has set them on a computer. They include the hold time, the sound while holding the button, the alarm sound, the weekly test alarm, opening hours and relay addresses.

Before choosing an alarm sound, click Play next to it on a computer near your fire alarm panel. If it sounds anything like your fire alarm, choose another pattern.

## The audit log

Each computer keeps a record of alarms, test alarms, computers added and removed, and settings changes. On the Admin tab, under Audit log, click Copy as CSV to paste it into a spreadsheet.

## If every admin computer is lost

On any computer still in the practice, open the Settings tab and click Recover admin access. Enter where the recovery kit file is (for example on the USB stick) and its passphrase, then click Make this computer an admin. Then make a second admin, and remove the lost computers.

## Changing the recovery passphrase

If someone who knew the passphrase leaves, or you think it has been seen, make a new recovery kit. On the Admin tab, under Recovery kit, enter where the current kit is and its passphrase, choose a new passphrase, and click Make a new recovery kit.

The old kit still works with the old passphrase, so destroy it and every copy once the new kit is stored safely. If the old kit itself may have been copied, a new kit does not help: ask your IT provider about setting the practice up again.
