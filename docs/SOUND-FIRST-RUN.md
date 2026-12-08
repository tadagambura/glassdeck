# Sound: the first try

For Tao. It takes about 20 minutes, with one restart. Your friends in Discord will hear your mic and your soundboard together, without VoiceMeeter.

You can stop at any point. **To go back, turn Friends off on the tablet and pick your old input and output device in Discord.** Keep VoiceMeeter installed until all of this works.

## Before you start

- [ ] Leave the call. The test plays a beep that friends would hear.
- [ ] Take a photo of VoiceMeeter's window, and of **Voice & Video** in Discord's settings. Then you can always put it back.
- [ ] The tablet has the new GlassDeck app.

## 1. Install the virtual microphone (once)

- [ ] Extract the new ZIP into a new folder, open its `pc` folder and double-click `install.cmd`.
- [ ] It asks about VB-CABLE, a free driver made by VB-Audio. Type **yes**. With **no**, the soundboard works as before, but only you hear it.
- [ ] VB-Audio's own window opens. Click **Install Driver**, wait until it says it's done, and close it.
- [ ] Answer the other questions. When the installer is finished, **restart the PC**.

## 2. Put VoiceMeeter aside

VoiceMeeter normally keeps your headset for itself, so GlassDeck can't use it at the same time. Don't remove it yet, only close it.

- [ ] On the PC, open **Settings > System > Sound**. Choose your headset for output and the **4-ME6S** for input. Do this first: if Windows still plays into VoiceMeeter when you close it, the PC is silent.
- [ ] In VoiceMeeter, click **Menu**. Turn off starting with Windows, then shut VoiceMeeter down. Closing the window may not be enough.
- [ ] Play a video. Do you hear it in your headset?

## 3. Turn it on

- [ ] On the tablet, open **Sound** and tap **Friends**.
- [ ] Turn on **Friends hear my mic and the soundboard**.
- [ ] Under **Microphone**, tap the **4-ME6S**. Under **Headset**, tap your headset. Don't leave them on "Same as Windows".
- [ ] Talk. The bar under Microphone should move.

## 4. Check it

- [ ] Tap **Check** and say something. After a few seconds you hear one short beep.

*What should happen:* Mic, Friends and Headset all turn green. If one is red, it says what to do. Do that and tap **Check** again.

| If it says | Then |
|---|---|
| VoiceMeeter keeps the headset (or microphone) for itself | VoiceMeeter is still running. Shut it down from its Menu. |
| GlassDeck had to guess | Pick your own microphone or headset, as in step 3. |
| Windows plays everything into VoiceMeeter, or into CABLE Input | Choose your headset in Settings > System > Sound. |
| On but silent | Look for a mute button on the mic. |

## 5. Set up Discord (once)

- [ ] Open Discord's settings, then **Voice & Video**.
- [ ] Input device: **CABLE Output (VB-Audio Virtual Cable)**.
- [ ] Output device: **your headset**. Not VoiceMeeter, and not CABLE Input.
- [ ] Turn **noise suppression** off. It is made to remove everything that isn't a voice, so it can remove your sounds too.

## 6. Try it with a friend

- [ ] Call a friend. Can they hear you?
- [ ] Tap a sound. Do you both hear it?
- [ ] Is it too loud for them? Lower **Soundboard to friends** in the mixer. Your own headset has its own slider.
- [ ] Do they hear themselves, or your game? They shouldn't.

## 7. Remove VoiceMeeter, later

Only when the sound has worked for a few days, also after a restart.

- [ ] Run VoiceMeeter's setup program again, click **Remove**, and restart the PC. **Leave VB-CABLE installed:** it's from the same maker, but GlassDeck needs it.
- [ ] Look at **Settings > System > Sound** once more, then tap **Check** on the tablet.

## Turn everything off again

- [ ] On the tablet: **Sound > Friends**, and turn the switch off. GlassDeck lets go of your mic, and your apps get their own volume back.
- [ ] In Discord, choose the **4-ME6S** as the input device. **If you forget this, friends can't hear you.**
- [ ] To use VoiceMeeter again, start it and put back what is in your photos.

VB-CABLE can stay. It does nothing when it isn't used.

## Tell Tada afterwards

- Did Check turn all green? If not, what did it say, word for word?
- Did your friends hear you and the sounds clearly? Any crackling, echo or delay?
- Did it still work after a restart?
