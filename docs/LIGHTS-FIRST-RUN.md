# Lights: the first try

For Tao. It takes about 15 minutes, with one restart at the end. Your fans, cooler, keyboard and other lights each get their own effect, and the PC remembers it.

You can stop at any point. Nothing here can break a light. **If it looks wrong, choose a colour on the Lighting card and tap Set.** Everything then goes to that one colour.

## Are the fans dark after the update?

That can happen once. GlassDeck doesn't know your old colour.

- [ ] On the tablet, go to the **Lighting** card on Home. Choose a colour and tap **Set**.

From then on, GlassDeck remembers what you choose.

## Before you start

- [ ] The PC and the tablet both have the new GlassDeck.
- [ ] You can see the fans and the cooler. Some light is easier to see in a dark room.

## 1. Count the small lights

Your fans and cooler are plugged into two places on the motherboard, called **D_LED1** and **D_LED2**. GlassDeck needs to know how many small lights (LEDs) are on each. They are set to 2 and 7 now. That looks like the number of fans, but one fan has many LEDs.

- [ ] On the Lighting card, tap **Effects**, then **D_LED1**, then the button that says how many LEDs it has. If the card shows an orange **Set up** button, tap that instead.
- [ ] Tap **Find it by eye**. One LED turns red. The ones before it are blue.
- [ ] See which fans light up. Under **What's plugged in**, type a name, such as "Case fans" or "AIO".
- [ ] Tap **+10** and **+1** to move the red light along, until it is on the **very last** LED. If the red light disappears, you went too far: go back with **−1**.
- [ ] Tap **Save**.
- [ ] Do the same for **D_LED2**.

*What should happen:* the red light moves from LED to LED, and from one fan to the next.

| If | Then |
|---|---|
| Several fans show exactly the same | They share one signal. Count the LEDs of just one of them. |
| Nothing lights up, however far you go | Tap **Stop**. Maybe nothing is plugged in there. Tell Tada. |
| The red light is still not at the end at 256 | Save 256 and tell Tada. |

## 2. Choose effects

- [ ] Tap **Effects**. With **All** chosen, tap **Rainbow**. Do all the fans join in?
- [ ] Choose one part, such as your case fans, and give it another effect. The others should stay as they are.
- [ ] Try the colour, **Brightness** and **Speed**. A grey one doesn't do anything for that effect.

Not every light has every effect. With **All**, a light without Rainbow gets Colour cycle.

**Rainbow and Wave on the fans are drawn by GlassDeck. They freeze when GlassDeck isn't running on the PC.** That's normal. They go on when it runs again.

## 3. Save it

- [ ] Make it look the way you like, tap **Save as…** and type a name.
- [ ] Change something, then tap the name. Does your look come back?

Hold a name to replace or delete it.

## 4. Restart the PC

- [ ] Restart the PC, log in, and wait a minute.

*What should happen:* the lights come back the way you left them, without touching the tablet. They may be dark or another colour until then.

## If something isn't right

| If | Then |
|---|---|
| The lights change back by themselves | Another program is changing them too, probably GIGABYTE Control Center. Turn its lighting off, or tell Tada. |
| Some lights never change | On the PC, open GlassDeck's `pc` folder and double-click `lights-report.cmd`. Send Tada the file "GlassDeck lights" from your desktop. It only looks and changes nothing. |
| The Lighting card has no **Effects** button | Wait a minute. If it's still missing, restart the PC. |

## Tell Tada afterwards

- How many LEDs did you count on D_LED1 and on D_LED2, and what is plugged into each?
- Does every fan light up? Does the cooler?
- Were Rainbow and Wave smooth?
- Did everything come back after the restart?
- If the PC has been asleep: were the lights still right after it woke up?
