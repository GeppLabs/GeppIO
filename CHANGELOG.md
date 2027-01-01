# Changelog

One entry per delivered version. The workspace version in `Cargo.toml` equals the first heading below.

## 0.2.0-beta.133

- What the application shows does not change, and every stored file is read and written as before. There is still no way to install a plugin: what follows is of the area of one, which only GeppIO's test build shows.
- **A formatted text can be copied whole.** A plugin can put GeppIO's own control "Copy the whole text" beside one. It copies the text as it was written, with its signs, such as # and *, and shows a check mark for two seconds. It is off while not all of the text can be seen: while it still comes, while it is hidden, and when it goes on past what the area shows.
- A plugin can neither press that control nor put the keyboard on it, and it does not hear that someone copied.
- **A plugin can put a piece at the end of a text** that it set for its areas, so one that grows is not sent again whole each time. A piece that does not begin where the text ends is refused. That place is a length: a plugin that gives the same field another text waits first until its earlier pieces are answered.
- **A long text that was cut for want of room is shown whole again once there is room.** The formatted texts of one plugin have a limit together, and one that did not fit stayed cut until the plugin changed something, even after another one got shorter.
- In the plugin API there are a new kind, `copyButton`, and a new method, `ui.append`, and the documentation says what they do. The engine's module was built again for the method.

## 0.2.0-beta.132

- There is still no way to install a plugin and no plugin can start a program, so nothing visible changes.
- Inside GeppIO, the permission to start a program is there now, each program by itself. A plugin says in its manifest the name of each program it asks for, what for and which variables it changes for it. Allowing one allows no other, and one that is asked for in another way later waits for a new question. Only a plugin that GeppIO itself publishes can ask, and there is none yet.
- A plugin cannot ask for a change of the known variables that decide which program runs, whose folders are used or whom to trust on the network.
- **The list of the projects that GeppIO knows is written in a new version of its file** (`projects.json`), the next time it changes. The list that you have is read whole, with the trust and the sharing in it. An earlier version of GeppIO does not read the new file: it leaves it as it is, says so in the bell, and trusts and shares nothing meanwhile. 0.2.0-beta.131 also offers, in its window "Projects", to start a new list, which keeps that file beside it.
- The file with the permissions of the plugins has a new version too. No version of GeppIO ever wrote a permission in it, and an older one is not read.

## 0.2.0-beta.131

- **"Manage projects…", in the project's menu, opens a window with the projects that GeppIO knows:** each with its path, whether you trust it and who can see it. The menu of a row trusts a project, says who can see it, stops trusting it, stops sharing it and removes it from the list; its folder stays on disk. It also opens while no folder is open.
- **A project is trusted only by you, and GeppIO asks first.** The question hangs from the title bar with GeppIO's mark, and everything else darkens. It says what you allow, shows the folder's name and its whole path, and asks who can see the project: only GeppIO, the plugins that you choose, or all of them. "Trust", or "Save" for a project that you trust already, can be pressed after a second in which you press nothing; in a window with no room for all that you allow, once you have scrolled through it. "Not now" and Escape answer at once, and a click outside does not close it.
- **If the folder is not the same one when you answer, or you stopped trusting or sharing the project meanwhile, nothing new is allowed.** What you allow for good counts once it is saved, and what you take away counts at once. If what you took away cannot be saved, the bell says so, and so does the row of a project that is still in the list; it then lasts only until GeppIO closes. If you close GeppIO right after, it waits a moment for that to be saved, and tells you before it closes when it could not be.
- **On a drive whose folders cannot be told apart for good,** such as most USB sticks, or with "Remember project and saved tabs" off, the answer lasts until GeppIO closes. GeppIO holds the folder meanwhile, so Windows can neither eject that drive nor rename a folder that this one is in before you stop trusting the project or GeppIO closes.
- **A list of projects that is damaged can be replaced:** "Start a new list" keeps the old file beside the new one.
- What a window shows over a comparison or over the scroll bar of the terminal's toolbar, such as a dialog, now takes the wheel and the presses there. Before, they reached what was below.
- No plugin can be installed yet, so trusting or sharing a project gives nothing to anybody today.

## 0.2.0-beta.130

- **The ring that shows where the keyboard is fills nothing any more.** Around a control without a background of its own it was a block of one colour behind the words. In the light theme nobody could read them there: buttons such as "Cancel", the name of the project in the title bar, the list of apps, the library of bars, the catalog, the compositions, the changes and the history of Git, the results of a search in the project. It is a line around the control now, and at the edge of a list or of the main area it lies inside, so that no side of it is cut. Elsewhere a control with a background of its own looks as before, but for a composition in the catalog.
- The ring of a composition in the catalog has the colour of all the others now.
- While its menu is open, the picture of your profile has a line around it, no longer a disc behind it.
- GeppIO builds with GeppUI 0.1.20 now, up from 0.1.19.
- Every stored file is read and written as before.

## 0.2.0-beta.129

- What the application shows does not change, and every stored file is read and written as before. There is still no way to install a plugin: what follows is of the area of one, which only GeppIO's test build shows.
- **A plugin's area shows a formatted text:** headings, lists, quotations, emphasis, links, and code in the colours of the code editor with a control that copies it. A code can stand by itself too. The plugin chooses no size, letter or colour in them.
- **A text can grow while it comes.** Its last part changes, and nothing above it moves. A code at its end has no control that copies it until the text is whole, so nobody copies half of a command. When a code that can be copied changes, its control gives up the focus: a key pressed for one code never copies another.
- **A link is its text and its whole address,** and cannot be pressed. Nothing in such a text loads something, runs something or hides a part of itself.
- One area shows up to 16,384 paragraphs, items and parts of code. A line says so when there are more.
- What a plugin sets for its areas can be a text of 262,144 characters, up from 4,096. It is read apart from the interface, in turns, so a long one holds up neither the window nor another plugin. All the texts of a plugin together have a limit too, and a line says when one of them goes on past it.
- **More than four marks over one letter are cut in every script** in what a plugin writes, and not only in the most common ones. Up to four stay, one more than before, as some scripts need; in a formatted text and in a code, three.
- In the plugin API there are two new kinds, `richText` and `codeBlock`, and the documentation says what they show, what they take and how a text grows.

## 0.2.0-beta.128

- There is still no way to install a plugin, so nothing visible changes, and every stored file is read and written as before.
- The bell now says when plugins could not start or were ended by an error of GeppIO, when one of them could not be read, and when their permissions or a plugin's saved data could not be read or saved. Until now only a note in the diagnostics folder had it, and a plugin's data that could not be read was not even there; it is now. Each entry goes by itself once it is solved, and that of a file names it, so that you can put a copy back while GeppIO is closed.
- What could not be saved is also said in a passing message, one at a time and the permissions first: it may be lost if GeppIO closes, and a permission that you took away may come back.

## 0.2.0-beta.127

- **The colours of a line of code cannot close GeppIO or hold it up any more.** A line with thousands of tags of a script language, one in another, could close it. One with many beginnings and no end could keep it from answering, and so could a document with many brackets that close none. A line that takes too long to read has no colours from some point on.
- The editor marks a blank that is no space, such as a no-break space, and a letter of which nothing is seen, since code does not take them for a space. In a text (`.txt`, `.md`, `.markdown`) a no-break space has no mark, except between the code fences of a Markdown document. The file keeps what it has.
- In PowerShell a `#` within a word begins no comment, and neither does one after a blank or a sign that a backtick makes a letter.
- GeppIO builds with GeppUI 0.1.19 now, up from 0.1.18.
- Every stored file is read and written as before. There is still no way to install a plugin: what follows of plugins shows only in GeppIO's test build.
- The place of a plugin's widget now says why it is empty: the plugin is turned off, is paused, may not show widgets, does not have that widget any more or could not be read. It said until now that a plugin was not installed, also of one that is. While the widget is on its way there it says nothing.
- A plugin that failed three times within ten minutes says in its widget's place that it stopped working, with a button beside it that starts it again.
- A plugin can bring a widget of its own into view, only in answer to what you just did in it, and not once you did something else or scrolled: the region of the widget opens and scrolls to it. One that has no place in your layout is not put there: GeppIO tells you where to add it.
- The timed runs cover a plugin's widget too: a key in its field, a step of the wheel in its list, the answer to a press, and the way back from GeppIO Code.

## 0.2.0-beta.126

- Nothing visible changes, and every stored file is read and written as before.
- Inside GeppIO, a plugin can now ask for the projects that you share with it, with a permission of its own, "Shared projects". Of each one it is told the name, whether you trust it and a key that no other plugin has, never its path (a whole drive is named by its letter), nor that there are others: a project that you did not share and one that does not exist get the same answer. It hears when that list changes. When a project leaves what a plugin may see, every answer that this running GeppIO makes from then on is without it, however busy the plugin is. A trust that ends stays ended until GeppIO closes, also when the file cannot be saved.
- What was shared with one plugin ends when it is uninstalled: installed again, it sees only what every plugin may see.
- No plugin sees a project yet: none can be installed, and there is no screen to trust or to share one.

## 0.2.0-beta.125

- What the application shows does not change, and every stored file is read and written as before. There is still no way to install a plugin: what follows is of the area of one, which only GeppIO's test build shows.
- **In a row of a plugin's area, a button beside a long text is whole.** The text gives way first and is cut, and so does what takes the rest of the row. Buttons, badges, icons, dividers and selections keep their width, and so do switches, checkboxes and options that are not too long, and groups of these. They get narrower only when nothing else can, and none is drawn over another.
- **A plugin that draws without end has a pace.** Each of its areas shows 30 trees as they come and then about 15 a second, always the latest, and what it sets has the same pace. What a person does in one of its areas gives all of them the 30 back, so the first answers wait for nothing; a letter that they type gives back one. No plugin waits for the pace of another.
- **The ring around a control that has the focus is whole at the edge** of a plugin's area, and of what scrolls in it: 3 pixels are free there.
- In the plugin API, the documentation says what gives way in a row and when a row needs `wrap`, how often trees and values are shown, and what order is kept between them.

## 0.2.0-beta.124

- Nothing visible changes, and every stored file is read and written as before. There is still no way to install a plugin.
- Inside GeppIO, a plugin's widget now has its place in the window: in the catalog, in the layout and over all of Main. Wherever GeppIO names the widget it says whose it is, so a title alone never passes for one of GeppIO's; where the name has no room, a tooltip has all of it. A plugin starts when its widget comes into view, never because it is listed or being placed. The widget keeps its place when its plugin fails, is paused, updated, turned off or taken away.
- While you edit the layout, a plugin's widget shows and answers nothing, and neither showing nor placing a widget starts a plugin. One that is already at work goes on; one that ends meanwhile comes back for its widget when you finish, unless you stopped it. A timer of the plugin's own, or another plugin's call, still starts it, as when it has no widget.
- GeppIO's test build can open with test plugins, each allowed its widgets and nothing else. The released application holds none, and a check refuses one that does.
- GeppIO builds with GeppUI 0.1.18.

## 0.2.0-beta.123

- What the application shows does not change, and every stored file is read and written as before. Nothing starts a plugin yet, and no window shows an area of one. This version changes how such an area shows much content.
- **A view of a plugin's area that is more than one drawing is there whole after some frames.** It fills from the top down. Before, an ellipsis stood for all that one drawing had no room for. Most views are there in the first frame or in the second, and what waits for its turn has an empty place as large as it is taken to be. The ellipsis stands only past what a view may hold in all, some 200 short lines one below the other, and at the end of a single text that is more than a whole drawing.
- Text in a script with thousands of signs is there whole too. A sign costs much only the first time that the area draws it, so a page of 43 lines takes 23 frames the first time, some 0.4 seconds, and three when the area comes back on screen.
- What the plugin sends while a view fills waits for that, 30 frames at the most, and only the latest of it is shown. The answer to something that you do in the area does not wait.
- Where so many texts change in the same moment that they are more than one drawing, some 130 to 170 short ones, the lower ones are an empty place for a frame or more. A table of four columns with up to 24 Latin letters in each, and a conversation whose last paragraph is no more than one drawing, have none.
- With a screen reader, what is past the edges of the view comes once all in view is there, also when it takes some frames.
- In the plugin API, a text that was drawn takes fewer units when it is drawn again, whatever its letters are, and another tree or other values take 2 units for each node. The documentation says how a view fills, what waits and what each thing takes.
- GeppIO builds with GeppUI 0.1.17 now, up from 0.1.16.

## 0.2.0-beta.122

- Nothing visible changes, and every stored file is read and written as before.
- Inside GeppIO, the engine that runs plugins now lets one draw in its widget or panel, change what it shows there and hear what you do in it. A drawing that is too large or too deep to be sent is refused in the plugin, which goes on. When a plugin fails over something you did, GeppIO's line about it in the plugin's log names the error and leaves out its message, which could quote what you wrote. No plugin has an area on screen yet: none can be installed, and no widget or panel is a plugin's.
- A timer that repeats and that a plugin clears while it starts will no longer come back when a busy computer cuts that start short.

## 0.2.0-beta.121

- In "Saved bars", most of the menu of a bar at the right of the list, or alone in it, did not work: a press on "Edit", "Archive bar" or "Delete bar" past the edge of the list only closed both. The whole menu works now.
- Nothing else you see changes, and every stored file is read and written as before.
- Inside GeppIO, what the status bar shows of Git, of the document and of the terminal is a list of items now, in the same order as before. Later, each plugin can have one item there, after GeppIO's at the start of the bar. GeppIO draws it, after a thin line, with a place for its text that has one width, so that a new value moves nothing. Its tooltip and a screen reader begin with "Plugin" and the plugin's name. At a glance its icon and its text can still be like those of one of GeppIO's. When there is no room, the items of the plugins are the first to go, each of them whole. Nothing starts a plugin yet, and there is still no way to install one.
- GeppIO builds with GeppUI 0.1.16 now, up from 0.1.15. Nothing that it shows changes with it.

## 0.2.0-beta.120

- Nothing visible changes, and every stored file is read and written as before.
- Inside GeppIO, the window can now follow the areas of plugins and tell a plugin what you do in one. What a plugin draws is worked out beside the interface, one area at a time, so typing and scrolling wait for none of it. What a plugin drew is gone at once when it is stopped or updated, or when it may not show it any more. A plugin moves the focus only between its own areas, and only as the answer to the last thing you did. No plugin has an area on screen yet: none can be installed, and no widget or panel is a plugin's.
- A plugin that this computer is too slow to run will start again after 10 seconds, then 20, then 40, up to 10 minutes, for what it shows and for its timers, until a run goes well or you do something in it. Before, it was to start every 10 seconds, or as often as a timer of it went off. A timer that went off for a run that ended before it could take it goes off again.

## 0.2.0-beta.119

- A layout that names a widget this GeppIO does not have opens now. Before, one such widget sent the whole layout to recovery. The widget keeps its place and its size and says why it is empty: "This version of GeppIO does not have this widget.", or "The plugin of this widget is not installed.". Its title is "Unavailable widget". In Edit you can move it, resize it in the areas where the layout has it, or remove it. One of a later version does not get smaller than it is, and once Edit has ended a removed one does not come back. The list of widgets does not offer it, and it works again when what it needs is back. "Import layout" in Settings takes a file with such a widget too.
- When you delete the bar that has such a widget, and no other bar has it, the widget leaves the layout with the bar, because nothing could show it again. An archived bar keeps it. The question before an archived bar is deleted says so now.
- Such a layout still opens in recovery when the widget is in tabs, was a panel at some time, is there twice (in one area or in two), is smaller than any widget may be, or has a name that differs from another's only in punctuation or capitals.
- When a composition brings a widget that this GeppIO does not have, the import calls it "Unavailable widget", where it showed an internal code before. A composition that you saved with such a widget is not exported, with the same message as before. One that came from a file is exported as it came, also as before.
- With GeppIO's own widgets nothing else you see changes, and every stored file is read and written as before. An earlier version opens a layout with an unknown widget in recovery, as it always did, and keeps the file.
- Inside GeppIO, the kinds of widget that a layout can have come from the same list that says who draws them, so that a plugin can add its own later. Nothing starts a plugin yet, and there is still no way to install one.

## 0.2.0-beta.118

- What the application shows does not change, and every stored file is written as before. Nothing starts a plugin yet, and no window shows an area of one. This version changes what such an area shows of much content.
- **What scrolls in a plugin's area is there whole, however long it is, where it lies one below the other.** Only what is in view is drawn. Before, one drawing paid for all of it, and an ellipsis stood for the rest. Now the ellipsis stands only where what is in view is more than one drawing has, and it moves as you scroll. One very long text, a row that is more than one drawing, and what stands around a list or a part that scrolls by itself still end in an ellipsis.
- In something long, what you read stays where it is when the plugin adds, takes away or changes something above it. At the very start of it, what comes in there is seen.
- In something long, Tab goes through every control in its order, also through those that are out of view, and brings each into view. A control that you scroll away from keeps the focus, and what you type goes on in it. In a row of a list, the list takes the focus, as before.
- With a screen reader, something long holds what is in view and, as far as one drawing pays for it, as much again past each end; Tab, the scroll keys, Home and End bring the rest.
- In the plugin API, each thing in something long takes 64 units of a drawing besides its own. The documentation says what is long, what stays in place and what does not: in what is not long, what comes in above still moves what is below it.
- A text that is written from the right and goes on in other lines takes more units than before, since its lines are made one by one.
- U+1D159, a musical sign that draws nothing, counts as an invisible character now, as others do that nobody sees. A name or a purpose with it is refused, also in the file of grants, which nothing fills yet.
- GeppIO builds with GeppUI 0.1.15 now, up from 0.1.14. Nothing that it shows changes with it.

## 0.2.0-beta.117

- A text field that was scrolled out of view comes back into view when you write in it. Before, what you wrote went where you could not see it. While the caret of a text field or of the editor is out of view, the window is no longer drawn twice a second for it. GeppIO builds with GeppUI 0.1.14 now, up from 0.1.12.
- Nothing else that the application shows changes, and every stored file is read and written as before. Nothing starts a plugin yet, and there is still no way to install one. The rest of this version changes what happens when a plugin asks GeppIO for much at once.
- A request of a plugin is no longer refused for coming too soon, nor for how many wait, and no error names the budget `rate` any more. It is done, and then the plugin waits for its next answer, call or event until it is back within its pace of 60 requests a second after the first 120. Before, a loop of a few hundred requests had to count them and ask again for the refused ones.
- A plugin that was behind its pace is still behind it when it starts again. Once that made it wait for more than a second in all, its log says so, once a minute at most.
- What a plugin asks for one caller no longer delays its answer to another, nor the answer to the same one: an answer goes out as soon as it is ready. So an answer may leave before a write that its handler did not wait for: `await` what the answer says is done.
- A request that had to wait inside its plugin is now judged by whom it was made for, also when it goes out after the answer to that caller. Before, it was judged by what let it go.
- A plugin asked for very many large answers at once now writes them in several steps, each with the 2 seconds that one event has, and other plugins have their turns between. Before, it had to write them all within those 2 seconds, which a slower computer may not be able to do.
- The engine's module was built again with this, so its recorded hash is a new one.

## 0.2.0-beta.116

- What the application shows does not change, and every stored file is read and written as before. Nothing starts a plugin yet, and there is still no way to install one. This version changes what one plugin can cost another once they run.
- What a plugin sends another now counts by the memory it takes there and not by the length of its text. A message of many small parts takes many times its text, and a few of them could end the plugin that got them.
- Such a message has a most of its own. Of small records about a thousand fit, and a plugin gives a longer list in parts; one text as long as before still fits, unless it is made of thousands of control characters.
- What a plugin holds of others' calls while it works on them counts too, until it answers them.
- Two plugins can no longer take all the places for calls that a third has: the last 16 of the 64 are for plugins with few calls there.
- A plugin that answers many calls at once with very large answers stops writing each of them where it becomes too much, so they take much less of the time it has. Whoever asked is told that the answer was too large, whatever its size, and the log of the plugin that answered says so too.
- A plugin that sends another a command hears only that it failed when that plugin answers anything but success, and not why. That it ended, took too long or may no longer be called is told as before.
- The engine's module was built again with this, so its recorded hash is a new one.

## 0.2.0-beta.115

- A name in Hebrew or Arabic no longer moves what comes after it in GeppIO's own messages. Before, the line of your last project could read `3 · name tabs` instead of `name · 3 tabs`, the tooltip of a renamed file could show the new name before the old one, and the date of a commit could come before its author. A message without such a name is the same as before.
- The parts of a path with such a folder or file stay in their order in the Explorer, Quick Open, the search, the tabs, Git's lists and the question before a file is replaced. Before, a path could be drawn as that of another folder, and two different files could look the same in Git's list of changes.
- In the texts of plugins, which GeppIO does not show yet, what follows such a name keeps its place too, unless the text itself begins in Hebrew or Arabic. On Windows, the characters that were to prevent it had no effect. The parts of a path can still trade places there.
- Known limit: the numbers inside a Hebrew or Arabic name are still read by the ordinary rules of such text, so `1 - 2` after such a letter in a file's name is read as `2 - 1`. And in a message, a date with `/` in the name of a layout or a bar that has such a letter is read in two pieces. A path inside a longer text, such as a commit's message, is not changed.
- In Quick Open, a press on a result still opens that result while a word is being composed with an input method: the list waits until the button goes up. If it goes up elsewhere, the list is then for all that the field says.
- GeppIO builds with GeppUI 0.1.12 now, up from 0.1.9. In a text field and in the editor, a word that an input method is composing stays as it is written when you go elsewhere, as one step of undo; before, the next letter typed there could take its place. A selection with the pointer ends when its field or editor leaves the screen. A long text of many different Chinese or Korean letters that has a Hebrew or Arabic letter in it, a commit's message for example, shows faster: 60,000 bytes took about 1.2 seconds and take about 0.3.

## 0.2.0-beta.114

- Inside GeppIO, GeppIO Code and the floating windows take what they show from the same list as the Workbench: the activities in the rail of GeppIO Code and their panels, the editor, the terminal, and the windows of the project search, of "Git changes" and of the project reports. Each of these is written down once, with all the places it can be in. What you see stays the same, and every stored file is read and written as before.

## 0.2.0-beta.113

- A terminal that starts, a file of a replacement in the project and the list of Quick Open wait while the Explorer works in the project folder. They now go on the moment it ends. Before, each looked again and again, 10 to 40 times a second, and went on at its next look.
- How long they wait is as before: the terminal gives up after 5 seconds, each of the two times that it may wait, and the replacement after 10, and Quick Open waits until its text changes or it closes. When another folder was opened meanwhile, the same one was opened again or it was closed, the terminal does not start and the file is not written.
- A terminal that had to wait right before its shell starts now looks at the project's folder once more. If the folder was renamed or replaced meanwhile, the terminal starts in your own folder and says so. Before, its shell could start at the old path.
- Nothing else changes, and every stored file is read and written as before.

## 0.2.0-beta.112

- Nothing visible changes, and every stored file is read and written as before.
- The open folder and the permission to use it have one place in the code now. The Explorer takes the permission from there for each of its operations and brings it back at the end, and until then no other part of GeppIO gets a copy.
- When such an operation ends, one place tells the open files, Git, the search, Quick Open and the project reports, in the same order as before. It does so also when you cancel the restoration of the last project at the question about a changed file, and when another operation takes the place of one. Nothing that shows changes with it.

## 0.2.0-beta.111

- Inside GeppIO, the Explorer, the editor, the terminal and "Git changes" are now registered in one list, each with the places it can be in, and the Workbench asks that list for what a frame, the floating Sidebar and a maximized widget show. This is the place where a plugin's own areas will enter; none can yet. What you see stays the same, but for the next point, and every stored file is read and written as before.
- In Edit, the picture of "Git changes" is its title over an empty frame, as that of the other widgets, both while it follows the pointer and while it flies after you let it go. Before, "Test widget" was written in it.

## 0.2.0-beta.110

- Four more characters that nobody sees show as a �: U+200E, U+200F, U+061C and U+070F. After one, numbers and signs could stand in other places than their own, so `1 - 2` could be read as `2 - 1`, in the name of a file as in code. Before, only the nine that turn a whole text had the mark. The text itself does not change: what is opened, copied, searched and saved has the true characters. Hebrew and Arabic stay readable, and what joins or parts their letters stays as it is. U+206A to U+206F, old controls that nothing is to use any more, and U+FFF9 to U+FFFB, which set a note between the lines, have the mark too.
- Six blank letters (U+115F, U+1160, U+2800, U+3164, U+FFA0 and U+1D159) show as a � in a line with a Hebrew or Arabic letter, where they move numbers and signs in the same way. In any other line they stay as they are, as old Korean and Braille need them.
- Every control character in a name or a text from outside shows as a � too, and so do the separators of lines and of paragraphs. Before, nothing was shown for them, and with some of them the rest of a name was drawn over its beginning, so it could not be read. The editor keeps the signs that it has for them. A tab stays, and so does a line break where the text has more than one line, such as the message of a commit.
- A text in Hebrew or Arabic that needs more than one line begins on its first line now. Before, its end came first and its beginning last, so of "do not delete it" you could read "delete it". This goes for messages, questions, the title of a dialog, a tooltip, notifications, reports, a commit, a result of the search, a path in Quick Open, the import of a layout and the information about the project.
- **The title of a dialog that is too long for one line goes on in the next**, such as the path of a file in Git's comparison or a name in a question about it. Before, its end was cut without a sign and the close button was out of sight. It takes three lines at most; a longer one ends with an ellipsis, and its tooltip has all of it. A tooltip that is wider than the window goes on in the next line too, and so does the path of a file in a result of the search, which left the panel before.
- In Git's comparison, a line with Hebrew or Arabic letters is marked as changed as a whole, or, where a box parts the line, each part with such a letter. Before, only the part that changed was, and the numbers and signs beside it could be shown in other places: `א - 12` with a new last digit could be read as `1 - א2`.
- Git's comparison shows more characters as a box with their number: every control character but the tab, the separators of lines and of paragraphs, and those above that it had no box for. It scrolls to the end of each line now, also of one with many boxes or with many wide letters, such as Chinese ones. Before, the end of such a line was out of reach.
- Screen readers are told the line of the editor with the same marks. Before, they were told the characters that nobody sees, without a word about them.
- Known limits: a Hebrew or Arabic letter still moves the numbers and signs beside it, as in any such text, and nothing says so. In a Hebrew or Arabic text that uses U+200E to keep numbers in their place after a letter, the mark does not keep them: `1 - 2` there is read from the right now, as after the letter alone. Two names can still look the same, with a blank or a joiner that is not seen or with a letter of the same shape. Two blanks that keep words together (U+00A0 and U+202F) keep numbers beside them together too, and have no mark. Signs that are drawn over a letter can be piled up in a name, and cover what is beside it; a single sign that is wider than its place, such as many emojis joined into one, is cut at the edge. The terminal leaves out the characters that nobody sees, without a sign. The name of a widget or of a bar in their libraries has two lines at most, and is cut as before.

## 0.2.0-beta.109

- The part of GeppIO that runs plugins is now inside the application, before any plugin can be installed: the executable grows by 3.3 MB. What it shows does not change, and without a plugin every stored file is read and written as before.
- That part is kept compressed in the executable, and is unpacked, checked and loaded only when there is a plugin that is enabled. There is still no way to install one, so nothing is unpacked, and GeppIO starts, works and uses memory as before.
- Until GeppIO has the screens where a person approves what a plugin may do, a plugin can do nothing that needs approval. What the file with the permissions says beyond that was approved by nobody, and is taken out of it when plugins start.
- When something of the plugins fails and no screen can say it yet, GeppIO notes it in its diagnostics folder, when that can be written and, as GeppIO closes, when there is time for it: permissions or a plugin's data that could not be read or saved, a plugin that was refused, or why none runs. The notes hold nothing that a plugin or a person wrote, the ten most recent files are kept, and nothing is sent anywhere.

## 0.2.0-beta.108

- GeppIO builds with GeppUI 0.1.8, which changes some of its controls. The next points say what you see; no text changes, and every stored file is read and written as before.
- A list of options that opens upwards no longer covers its control, such as that of the document's language in the status bar. With no room for one option on either side, it covers a part of it. Any list of options is at most 12 options high, or fewer in a low window, and scrolls past that. What does not fit, in an option or in the closed control, ends with an ellipsis. A press on the control of an open list closes it; before, the list came back.
- With a screen reader, each option of an open list also says its place among all of them. That a row or a tab has the focus is said only while its list or its strip has it.
- In a text field, undo takes back in one step a word composed with an input method.
- Tab brings the control that it comes to into view where the place around it scrolls, as in the Sidebar, in Settings and in the catalog. Before, the keys could go to a control that nobody saw. A press moves nothing.
- In the Explorer, a press on "Try again" or "Stop" no longer chooses the row under it. When the chosen row goes and another one takes its place, Enter first chooses that one, and the next Enter opens it. This is rare: the folder above the item that went, and the neighbour the Explorer goes to when another program deletes it, count as chosen, as before.
- A press on a control that is turned off leaves the keyboard where it was.
- The switcher of applications in the title bar is no wider than its place, and scrolls sideways when it does not fit.
- A widget that you hold still while you move or resize it no longer keeps the window drawing.
- GeppIO now has the part that is to draw a plugin's areas, `geppio-plugin-ui`, with the components and the theme of the rest of GeppIO. Nothing in the application runs plugins yet, and no window shows an area of one. The next points say how an area works once one does.
- It draws every component of the plugin API: the layout, texts, icons, badges, buttons, text fields, toggles, checkboxes, menus of options, options side by side, lists, tabs and what an area shows when it has nothing.
- What you type, choose, turn on or scroll in an area stays from one drawing to the next until the plugin changes it on purpose or starts again, and so does the focus. A plugin takes the focus neither by what it draws nor late: only its answer to the last thing you did moves it, and not while a dialog is open or opens at that moment, or once you left the area. When what has the focus goes away, is hidden or is turned off, the area itself takes the focus, so that no key acts where you cannot see it.
- A row of an area is activated only when it is the chosen one. When another row comes to its place, the first Enter only chooses it, and a double click counts only when both presses were on the same row.
- An area whose content is higher than its place scrolls by itself, so nothing that you should read is cut without a sign of it. Something that scrolls inside it keeps at least the height of two rows, or of all that it holds, when that is less.
- One drawing of an area has a limit, counted in all that it builds and not only in its text. What it has no room for is not drawn, and an ellipsis shows that there is more. The field that you are writing in is always drawn.
- Assistive technology finds each area as a group with a name that says whose it is.
- In the plugin API, options side by side are at most 32 and tabs at most 64; a menu of options and a list take as many as before. It also says how much room each component takes, what each key does, which act chooses a row and which activates it, and how much one drawing takes.

## 0.2.0-beta.107

- GeppIO now keeps the list of the projects you open, in the file `projects.json` of its data folder. A folder enters the list when you open it, and also when GeppIO restores the last project. Nothing shows the list yet, and no plugin can read it.
- Opening a folder does not wait for it. The folder is on screen first, and then GeppIO looks at it once more and writes the list in the background. If another folder has taken its place by then, nothing is written.
- With "Remember project and saved tabs" off, nothing about a folder that you open is written to the list, except that a project is no longer trusted. It is the same when you turn it off while a folder is still on its way to the list. What the list already has stays there.
- If the list cannot be read, because the file is damaged, is a link or comes from a newer version, GeppIO keeps the file as it is and tells you in the notifications, once until it is solved. Your folders open and work as before.
- When two copies of GeppIO run, each one reads the list again before it writes, so it does not undo what the other one wrote. Two cases remain: in a full list (256 projects), a folder that the other copy has open can leave the list, and what both write at the same instant can be lost. Only one of the two can save the project it remembers. The other one says that the local session could not be confirmed, and the folders that it opens from then on are known for that run only.
- Trust is prepared, and nothing asks for it yet: when a trusted project is found at another path in the same folders, GeppIO first looks at the path it had; inside other folders the trust ends at once. If the same folder is still there, the drive was copied, and the project is no longer trusted. It is the same when there is a link on the way, which GeppIO does not follow, and when that drive fails or does not answer in 15 seconds. A trust that ended does not come back while GeppIO runs, whatever happens to the file. If that could not be saved, GeppIO tells you, once until it is solved, and tries again with each folder that you open.
- Known limits: a list that cannot be read cannot be repaired inside GeppIO yet, and a project cannot be taken out of the list by hand. When GeppIO closes right after a folder opens, the folder may enter the list only the next time you open it.

## 0.2.0-beta.106

- What the application shows does not change, and every stored file is read and written as before. Nothing starts a plugin yet, and there is still no way to install one.
- GeppIO now has the thread its plugins will run on, apart from the one that draws the window. The window leaves a message there and goes on; the answer comes later. So no plugin, however long it works, can hold the window. The next points say how it works once a plugin runs.
- While no plugin has anything to do that thread sleeps without a timer. A message wakes it, the next moment a plugin waits for, or a write that failed. Without a plugin there is no thread.
- Stopping, pausing, disabling or uninstalling a plugin comes before anything else that waits for that thread, and has places of its own when much waits.
- A plugin that is installed starts with no permission, also when the same one was there before and closing came in the middle of its removal, or the file with the permissions could not be read or written then.
- Plugins start only after what they left to be saved before is on the disk. When the disk needs more than 5 seconds for it, none starts, so none runs with a permission that was taken back.
- What plugins draw is handed to the window once it took what came before, and always the latest, so a plugin that draws without end makes no queue. No window draws it yet.
- What a person does in a plugin's area counts from the moment they did it, also when GeppIO passes it on late.
- When GeppIO closes, the plugins end first, so that what they keep is saved, and then what still waits to be written is written; both within the two seconds the closing already had. A change to permissions that could not be saved before is tried once more then.
- When a plugin keeps again a value that it keeps already, GeppIO no longer goes through all its data to find that nothing changed.
- An error of the part that runs the plugins ends the plugins and not the application. It leaves a report in the diagnostics folder, at most four in a run, beside those of the application and never in their place, and shows no message about an unexpected error.

## 0.2.0-beta.105

- Nothing visible changes. GeppIO, its interface library and the engine that runs plugins are built with Rust 1.101.0, the newest stable version; before, with 1.100.0. The engine's module was built again with it, so its recorded hash is a new one.
- From now on GeppIO follows the stable versions of Rust, each in a delivery of its own with every test.
- The rest is one conversion in the code that nothing used, taken out because the new version's checks refuse it, and GeppUI 0.1.7, whose components are those of 0.1.6.

## 0.2.0-beta.104

- While a notice shows at the bottom of the window, GeppIO no longer draws the whole window all the time. Before, it did so at the screen's rate for the 3.2 seconds of each notice, such as the one that Edit shows when it opens or after a widget is moved. Now the window is drawn when the notice comes and when it leaves, and between them only if something else changes.
- In Edit, when you drag a bar up or down in the rail, the bars that it passes now always slide to their places, also while the pointer stands still. Before, that depended on something else being drawn at that moment, such as a notice; otherwise they waited for the pointer to move again. With reduced motion they change places at once, as before.
- The rest is not seen: the list behind the bell can tell GeppIO's notifications from a plugin's, and nothing posts to it yet; and the application cases wait longer before they fail.

## 0.2.0-beta.103

- What the application shows does not change, and every stored file is read and written as before.
- GeppIO's model now has a list of the projects it knows and the format of its file, `projects.json`: which folder each project is, the name you give it, who created it, which plugins may see it, whether you trust it, when it entered the list and when you last opened it. Nothing uses the list yet, no screen asks about trust, and nothing reads or writes the file. The next points say how the list will work.
- A project is its folder, not the folder's path. Renamed or moved on its drive it stays the same project, and another folder in its place is a new one, not trusted. The trust you give stays when only names change, the folder's own or those of the folders above it, and ends when the folder is moved into another one.
- The list has at most 256 projects. When you open another folder, one that you opened before, decided nothing about and do not have open can leave: the one whose path the new folder has or, in a full list, the one opened longest ago. If none can leave, the new folder opens and is not listed. A plugin never takes a project out, and plugins create at most 128.
- Known limits: a folder on a drive that does not tell its folders apart, such a drive itself, and a folder with a very long or very deep path open and are not listed. On FAT and exFAT drives, such as many USB sticks, a folder can come back as a new project and, rarely, a new folder can pass for a deleted one, trust included. A folder and its copy on a copied disk count as one project.
- The rest is tests, a limit of values for stored files that only this format uses, two small checks that moved to the crate that reads stored files, and the documentation, where the order of the folders in the remembered project's file is corrected.

## 0.2.0-beta.102

- The search in the project and "Open project file" go to the folders that Git ignores, such as the output of a build, after everything else. They are still searched and offered, and what is found in them comes at the end of the list. Before, they came in the order of their names, so a large one could use up the 30 seconds or the 1,000 matches of a search before it reached your own files.
- In "Open project file" a file in an ignored folder comes after every other match, even if its name fits better.
- Known limits: GeppIO learns which folders are ignored from the check of the project that it makes for the branch in the status bar, and a search does not wait for that check. So the first search after a project opens can have another order than the next, and without a repository, or while Git has not been able to check the project, the order is as before. A single ignored file keeps its place, and so does a submodule. In the search an ignored folder also keeps its place when the filter by path asks for it or for something in it.
- The rest is test tooling: two measures described in the test guide.

## 0.2.0-beta.101

- Nothing visible changes. What several parts of the interface use, their texts in the current language, the message boxes that ask something, the dialog that picks the project's folder, the layers above everything during a drag, small controls and a few helpers, goes into a crate of its own, `geppio-app-core`. The parts to come use it without knowing the window.

## 0.2.0-beta.100

- The search in the project reads every file that it visits, up to 1 MB each. Before, it stopped once it had read 32 MB in all, so in a large project most of the files were never looked at. A replacement can be asked for in what it finds in the other files too.
- Matches show as they are found, also when there are few. Before, a search with fewer than 100 matches showed nothing until it ended.
- It reads up to four files at a time and asks the disk less about each one. Two searches measured on one computer: 100,000 small files that had just been written took 6 seconds, and a real tree of 56,000 files that the computer had read before took 22.
- It still stops at 1,000 matches or after 30 seconds and says so. The matches come in the same order.
- Known limits: a file larger than 1 MB, one that is not text, one that has more than one name on the disk and one that is kept only online are left out and counted, as before. A project with tens of thousands of folders can still reach the 30 seconds, and the first search of a large project, whose files the computer did not read lately, may well do so; it keeps what it found by then. A filter by path does not make the search visit fewer folders.
- The rest is test tooling: two measures of the search, described in the test guide.

## 0.2.0-beta.99

- In Settings, the last language of the list can be chosen with the pointer. The list reaches past the edge of Settings; before, a press on an option there closed Settings and chose nothing. The lists of the dialog "Choose presentations" are corrected in the same way.
- With a dialog open, Tab and Shift+Tab stay among its controls also when the focus was behind it: the first press goes into the dialog. Before, it went on among the controls behind. The editor, its find box and the terminal keep Tab for themselves, also there.
- What GeppIO draws above everything in its window has one order now, which GeppUI keeps: notices, menus, dialogs with the messages under their fields, open lists, and, while they are dragged, the picture of a layout, the label of a bar from its library, the cover that keeps the pointer and the label of a widget that changes places. What opens in a dialog, such as the list of a choice, is above that dialog and under another one that opens later.
- The rest is repository tooling: GeppIO builds with GeppUI 0.1.6, and `xtask check policy` refuses a paint priority set outside that order.

## 0.2.0-beta.98

- What the application shows does not change, and every stored file is read and written as before. No window shows an area of a plugin yet, and nothing in the application runs plugins.
- GeppIO now has the part that stands between a plugin and the areas it is to draw in: a widget, a panel, an item of the status bar. It holds the latest that the plugin drew there and hands on what a person does, so neither waits for the other.
- What a person does in an area reaches the plugin in the order it happened. At most 16 acts wait for each area; past that the oldest goes, and the plugin is told how many it missed. They wait in room of their own, so nothing that other plugins send makes a click be lost, and a text that the person goes on typing comes whole though that room is full.
- A plugin can move the focus or bring one of its areas into view only as the answer to something the person did there less than two seconds before, and one act brings one area into view.
- An area opens only while the person allows the plugin that kind of area, and closes as soon as that ends, as the item of the status bar does. What the plugin drew stays while it sleeps, and goes when the plugin is stopped, paused, disabled, suspended, updated or uninstalled.
- After an update nothing that a person did on the version before reaches the new one.
- A plugin that fails while an area of it is in view starts again by itself, after a second and then after ten; the third failure suspends it. One that the computer was too slow for starts again after ten seconds, and is not suspended for that.
- All that a plugin draws in its areas has a limit together, and no more than that is read at one time; a drawing that may not be shown is not read.
- The time GeppIO takes to make what it hands a plugin, and to read and carry out what the plugin sends, counts in that plugin's share of time, and each message but a log line is read once instead of twice.

## 0.2.0-beta.97

- "Open project file" lists the whole project, up to 300,000 items. Before, it looked at 4,096 items at most, and at 512 in one folder, and listed only a part of a larger project. What it leaves out is as before, among others the folders that the search leaves out, such as `node_modules`, links, files with more than one name on the disk, and what the system gives no access to.
- Typing in it does not wait for the names to be compared, however many files the project has, and what it shows is for the last text typed. While a file opens the list stays as it is, and a text typed meanwhile has its own if that file does not open.
- The search in the project looks at the same files, and a replacement can be asked for in what it finds there. It still reads 32 MB of them at most and stops after 30 seconds, so in a large project it takes longer than before and can stop before the last file; it says so, as before.
- The results of the search now come in the order of the files' paths. On most disks that is nearly the order they had, but a name with `_` comes before one with a letter there, and a file `src.txt` before what is in the folder `src`.
- "Open project file" now has up to 2 minutes to list a project, instead of 30 seconds, and shows what it has found meanwhile. At the pace measured on one computer that is enough for 300,000 items. When it stops early it says "Partial listing", with what it found until then.
- Known limits: the list is made again each time "Open project file" opens. A project past 300,000 items is listed in part, and folders 32 levels down are not entered. While the project is being listed the dialog does not say how many files it has found, also with names in the list, and a screen reader hears the number at the end.
- The rest is test tooling, described in the test guide: four measures of the list and of the walk, and the application cases wait until the list for the last text is made.

## 0.2.0-beta.96

- What Git says of the project follows the disk. When another program changes a file, commits, stages or switches to another branch, the letters in the Explorer, the Git panel and the branch in the status bar show it by themselves, a little over a second later. "Refresh Git" is no longer needed for that.
- Nothing closes when that happens, and the keyboard stays where it is. The check shows nothing while it runs, waits while Edit is on or a file is being opened or saved, and gives way to whatever you ask for: a comparison, a stage or "Refresh Git" no longer waits for one that GeppIO started by itself. An open comparison stays, and the check waits until you close it. The history that is open stays as it is; when the branch has another commit by then, asking it for more says that the history changed, as before.
- The row of the Git panel that the keyboard is on stays under it after any check, as long as it says the same of its file. Before, each check of the whole project took the keyboard away from it.
- What a program writes in a folder that Git ignores, such as what a build puts out, or in a submodule, starts no check, once a check knows that folder. While a program goes on changing other files, GeppIO checks the project for about a tenth of the time at most, so in a large project the letters come later. While a program changes files faster than a check can end, the letters stay as they were; once it is done they can take half a minute, or longer in a large project. Nothing is checked while nothing changes, nor while the window is minimised.
- When a project was too large for Git to check, a `.gitignore` that another program writes has GeppIO check it again. Before, only one saved in GeppIO did.
- Known limits: a file that Git ignores by its own name, in a folder that it does not ignore, starts a check like any other file. On a drive that says it cannot report changes, GeppIO checks when you come back to the window.
- The rest is test tooling: two application cases go on with what another program does, and there are timed runs of it, described in the test guide.

## 0.2.0-beta.95

- A name can hold a character that is not seen and turns the direction of the text after it: `photo`, U+202E and `gpj.exe` would be read as `photoexe.jpg`. GeppIO shows such a character as the mark � in the names and texts that come from outside: files, folders, projects, branches and authors, paths, the results of a search and the preview of a replacement, a commit's subject and message, a project's reports, the names of layouts and bars, and what stands inside a message, a question or a tooltip. The rest of the text keeps its order. A screen reader is given the mark in these names too; as the text of a field or of the editor it still gets the character itself. In 0.2.0-beta.94 such a character turned the text there; before that version it did nothing. The editor, the text fields and the consents already showed the mark, the comparison shows the character's number in a box, and the terminal leaves it out.
- Only what is shown changes. Opening, renaming, searching, staging and saving use the true name and the true text.
- Still not right in a line with Hebrew or Arabic words: the mark on what a search found can be missing or cover the whole word, a result of two lines has the end of its text on the first, the folder of a file in Git's lists can lose its lighter colour, and in the comparison a word of which only a part changed has its letters out of order.

## 0.2.0-beta.94

- GeppIO draws its window with a newer version of its UI framework, the published 0.3.0. The screens stay as they were, but for these details.
- Hebrew and Arabic words are drawn from the right to the left, as they are read, and several in a row stand in that order too, with the numbers and the signs between them. Before, all letters stood from the left to the right. In the editor and in a text field the caret, a press and what is chosen follow the letters. The terminal draws each of these letters in its own column, in the order in which it was written: the cursor stands on its letter and the rest of the line in its columns, which they did not after such a word before. Arabic letters are no longer joined there. Not right yet with such words: in a search result the colour behind what was found can be missing, and in Git's comparison a word of which only a part changed has its letters out of order, and a number after such a word can have its digits in two places.
- Some characters turn the direction of the text after them without being seen. They did nothing before; with this version of the framework they work. The editor and a text field show such a character as a mark, �, and the terminal leaves it out, so that it turns nothing there. In the names of files, in the search results, in Git's lists and in messages they turn the text for now.
- When the mouse wheel turns before a tooltip came, the tooltip does not come any more over what has scrolled.
- A search result that starts with a tab starts further to the left, and a name that is cut to fit is never cut inside an emoji.
- Text of several lines copied in GeppIO reaches other programs with the line breaks of Windows. A window closed by its button, by Alt+F4 or from the taskbar leaves the screen when the writes to the disk have ended, after 2 seconds at most; before, it left first.
- At 200 % of the display's scale, and at 150 % with the interface at 125 %, the round picture of the profile had a thin grey line at four places of its edge; the ones at the top and at the left are gone.
- It opens sooner: on one computer the window was on screen 0.25 s after the start, and with the framework of before 0.34 s (medians of 12 launches). In timed runs of the test build a frame takes less time while a widget is dragged, and a typical one while a project of some 4,000 entries scrolls in the Explorer. A folder of 20,000 files, typing, opening a file and the memory in use show no clear difference. The program is 0.9 MB larger, 26 MB in all.
- Every package of another project that GeppIO is built from comes from the crates.io registry now, and none from a git repository. The first build of a clone no longer fetches six git repositories, about half a gigabyte on the disk of one computer; the packages that came in their place are 17 MB to download.
- While a screen reader is connected, the framework writes down the time of every frame and may look for time zone files at the root of the disk, where another account of the computer could have put one. GeppIO keeps it from looking there, unless a variable the person set sends it.
- The rest is repository tooling: the checks refuse any git source, any registry but crates.io, a second copy of the framework and a version that differs from the one GeppUI takes. Building GeppIO needs Rust 1.100.0 now; before, 1.98.1.

## 0.2.0-beta.93

- What the application shows does not change, and every stored file is read and written as before. Nothing in the application runs plugins yet.
- A plugin that asks GeppIO for very much at once now has it done at a pace: a part of what it asked goes out, and the rest follows as the answers come, in order within each thing it works on. What passes its rate is still refused. Before, such a plugin was ended as a faulty one, and the answers that waited for one that kept asking could grow for as long as it ran.
- A request that a plugin gives up leaves less behind: one that had not gone out is not done, and an answer that waits is dropped.
- A call that a plugin took from another counts until it is answered, also when the caller stopped waiting, so giving up and calling again brings a plugin no more work than it may have. Two callers together can still take all the room it has for calls, and what one alone sends can still use up its memory.
- A plugin's answer to a call goes out after what it asked for while it worked on that call, so none of that passes for the plugin's own doing. What it asks for once it has answered still can, when it asks for very much at once or has very much unanswered already; that is to be closed before a plugin gets a real permission. What it asks for later, on another occasion, always can.
- Once a plugin has started, a timer that it clears brings no event afterwards. One that a plugin sets again as it was, each time it starts, now goes on: before, it began anew, and in a plugin that others start often it never fired.
- One plugin's events can no longer take all the room that another plugin has for what waits.
- A plugin that sends very many small values or very long texts needs much less of its time for it. A value with too many levels or too many parts for GeppIO to read is refused by itself; before, it could end the plugin as a faulty one.

## 0.2.0-beta.92

- In Settings, "Back to settings" puts the keyboard on the entry of the page you came from, and Escape closes Settings from every page. Before, after a page was opened or left, Escape did nothing until you clicked somewhere.
- The keyboard goes on working when the button you pressed goes away with its box. In Edit, after a widget was placed from the box that asks where it goes, Escape and undo did nothing until a click. Now that widget, added or moved, has the keyboard: it shows the focus ring, and the arrow keys move it. When what went away is on screen again, it has the keyboard again, unless you went elsewhere meanwhile.
- Tab now goes to the text fields too: the searches (of a project, in a file, of the widget catalog) and the names that you type. Before, it passed over them, and only the pointer, or a screen that opened on one, put the keyboard there.
- When saving the active tab is refused because its file changed on disk, and the bar above the text already asks what to do, the message now sends you to that bar. Before, it pointed you to "Reload from disk", which discards your draft.
- In Edit, a quick drag of a File editor's title moves it. A widget, a composition's card or a bar that you drag over a File editor goes on following the pointer.

## 0.2.0-beta.91

- The Explorer follows the disk. What another program creates, renames or deletes in a folder that you have unfolded shows there by itself, a moment later. "Refresh tree" is no longer needed for that. A folded folder is looked at when you unfold it: one that you had open before shows for an instant what it had.
- Nothing opens, unfolds or scrolls away when that happens, and the keyboard stays where it was. The rows in view keep their place as far as the tree can scroll: only the ones below a change in view move. When the selected item goes, the selection takes the item that stands in its place: the same one under its new name, or else the next row, or the one before when none follows.
- A folder that another program renamed or replaced shows folded, as after a refresh. If the selected item was in it, the selection goes to that folder.
- A file that another program replaced by a new one of the same name, as many programs do when they save, opens from its row a moment later with no refresh, stays selected and keeps the mark of the open file. Before, its row was refused until a refresh.
- A name that you are typing stays, whatever changes around it. If another program replaced the file by one of the same name, the file that is there now gets the new name. The name is refused when its file or folder is gone or has another name by then, or when the folder around it was renamed or replaced.
- When an unfolded folder can no longer be listed, it says why above the rows it had. It lists again by itself when something changes in it and, if GeppIO could not read it, when you come back to the window.
- When creating or renaming something is refused, the tree also shows what GeppIO found in the folder while it checked. Before, it could go on with older rows.
- While a program writes many files, the tree changes at most four times a second, and less often in a large folder. While you edit the layout it waits, and shows the changes when you finish.
- Known limits: the Git mark of a file that another program created comes when GeppIO next checks the whole project: with "Refresh Git" or "Refresh tree", or after a save when the last check is long enough ago. While a project is open, the folders that contain it cannot be renamed; before, that was so only while one of its files was open. On a drive that says it cannot report changes, the Explorer looks when you come back to the window; "Refresh tree" looks at any time.
- The rest is test tooling: timed runs of a tree that follows the disk, described in the test guide, and four older tests that now try for longer, since a busy computer could make them fail.

## 0.2.0-beta.90

- What the application shows does not change, and every stored file is read and written as before. Nothing in the application runs plugins yet.
- The plugin API now has the messages between a plugin and its own areas. With them a plugin is to ask for a tree to be shown in an area, to change the values its texts follow, to ask for the focus to move there and to ask for an area to come into view.
- In return a plugin is to be told that a button, a row or its status bar item was activated, that an option, a row or a tab was chosen, what a field, a toggle or a checkbox holds when it changes, what a field holds when Enter is pressed in it, and that an area came into view or left it. None of these says which keys were pressed.
- The contract says that a plugin moves the focus or brings an area into view only in answer to something the person has just done in one of its areas or on its status bar item, and that a second click on a button that has gone off meanwhile does nothing.
- The part of GeppIO that is to run plugins, which the application does not use yet, checks each of these requests. While nothing draws a plugin, one that is in order and allowed is answered as unavailable.

## 0.2.0-beta.89

- A screen reader now says GeppIO's messages when they appear. Why a save, a file, a folder, a search or a change in the text was refused is said at once. What became of something is said after what is being read: a save, a file that another program changed or took away, the end of a search, how many items a slow listing found, what the last gesture in Edit did, and the answer of Quick Open once you stop typing. Before, almost none of them was said.
- A message that shows in two places is said once, and it is said also when its panel is not on the screen. Only the local copies, the reports and the compositions' dialogs say theirs while they are open. What is wrong with an open file is said again when you go back to its tab. A save, a file, a folder or a search that is refused again is said again.
- What another program does to the file of the tab you are in is said with the file's name; what is wrong with another tab's file you hear when you go to it. When a tab on screen has changes of yours and its file changes too, that is said at once, since you have to choose a text, or after what is being read if the tab had said so already. Up to three folders refused for one reason are said by their names, more by their number. When another program writes an open file again and again, you hear it once, and not again until the file has rested for five seconds.
- What comes and goes by itself, such as "Loading…", "Searching…" and what GeppIO asks Git on its own, is not said: you hear it when you go to it.
- When a refresh takes away the item you were on in the Explorer, you are now on the nearest folder above it that is still there. Before, you could end up on an item far from it.

## 0.2.0-beta.88

- What the application shows does not change, and every stored file is read and written as before. Nothing in the application runs plugins yet.
- The plugin API can now describe what a plugin's own area is to show: one tree of components for GeppIO itself to draw, such as texts, icons, buttons, text fields, lists and tabs. The first tree of an area may be a file that comes with the plugin, so that there is something to see before the plugin starts.
- A plugin has to name every control of a tree, so that it can be read aloud, and a color given by its name is to follow the theme. In what a person or a program wrote, characters that would hide or reorder the text around them are to be replaced, and a very long text is to be cut, with an ellipsis that says so.
- The contract says that what a person types or chooses in a plugin's area stays until the plugin changes it on purpose or starts again, so that an answer that comes late does not take back what was typed since.
- The English and the Portuguese text of a plugin's sentence must now have places for the same values, so no value goes missing in one language only. A text has at most 16 places.

## 0.2.0-beta.87

- What the application shows does not change, and every stored file is read and written as before. Nothing in the application runs plugins yet.
- The plugin API is at 1.1. A manifest can now say what its plugin adds to the interface: widgets for the catalog, each with its sizes and the areas it may go in; panels and one status bar item, each with its icon; and the texts of all of them. GeppIO can list them without running any code of the plugin, though the application does not do it yet. They grant nothing by themselves: each kind needs its permission declared.
- A plugin's texts live in one file per language, English always and Portuguese (Brazil) if the plugin gives it. With both, a text missing in one of them is refused, so no English sentence shows in the middle of a Portuguese screen. Titles and status texts never name GeppIO, and what GeppIO's own screens show of a plugin follows the display rules of its name and purposes.
- New texts, in English and pt-BR, name the four new permissions and say what each allows. No screen shows them yet.
- A manifest may have up to 64 KiB, instead of 16. One at 1.0 is otherwise read exactly as before.

## 0.2.0-beta.86

- In the Git panel and in the Git window, a file of the changes or of a commit shows its own name first and then the folder it is in, lighter. Where the row is narrow, the folder gives way first, and only a name that does not fit by itself is cut. Before, the row showed the whole path and cut its end, the file's name.
- In the terminal, the space that is left below the last row has the terminal's own background. Before, it was a black strip.
- When a project opens again with its files, GeppIO finds them with one listing of each folder on the way, however many files were open there. Before, it listed those folders again for each file.
- The window is no longer drawn again when GeppIO writes down which files a project has open and nothing it shows changed.
- With many items open, listing a folder again, sorting it and saving a file make the Explorer look at and copy less.

## 0.2.0-beta.85

- When a file changes on disk and its tab has unsaved changes, a bar above the text says so and offers two choices. "Use the disk version" shows the file's text and discards your changes, as its tooltip says; undo does not bring them back. "Keep mine" keeps your text, its undo history and its local copy, and leaves the file as it is: your next save replaces the version the bar told you about. In its first half second the bar takes no click, because the click may have been meant for the text. When the new content cannot be opened, or the file's folder was deleted and created again, no bar comes: the tab only says that the file changed, as before.
- Nothing is replaced before you choose, on the disk or in the tab. If the file changes again after "Keep mine", the bar comes back, and saving is refused until you choose.
- "Save file" now works at once when another program has just saved the file again with the same content. Before, it was refused until GeppIO had looked at the file, a moment later. "Save all", "Save as" over the same file, and a save when you close a tab or the window are still refused in that moment.
- "Reload from disk" now also works when a folder inside the project was deleted and created again with the file in it, as when Git switches branches. Right after a file is deleted, it says that the file is no longer on disk; before, it said that the file was unavailable.
- When another program writes a large open file again and again, its tab now shows the new text less often, so that it gets less in the way while you type in another tab. The longer a text takes to show, the longer the tab waits for the next one, up to 10 seconds. The last text always shows, and small files are as before.
- The rest is test tooling: two timed runs with an open file that another program writes, and the first measurements of how GeppIO follows open files.

## 0.2.0-beta.84

- A folder with a file or folder you have no access to now lists in the Explorer. That item shows dimmed, and its tooltip says "the system gives no access to this item". Before, the whole folder was refused with "Could not read the folder or item."
- Items that the Explorer cannot use (links, files with more than one name on the disk and, now, items you have no access to) now tell a screen reader what their tooltip says, after their name.
- When GeppIO checks a path of the project, it now starts at the drive and stops at the first link. Before, it asked about the path first, which could reach another computer through a link to a network place.

## 0.2.0-beta.83

- The Explorer shows up to 300,000 items at a time, three times as many as before. Beyond that it says "The Explorer shows at most 300,000 items. Open a smaller folder."
- Where most names are very long and in characters that take several bytes, such as Chinese ones, the Explorer can stop earlier, but never below about 119,000 items, and says "This folder is too large for the Explorer. Open a smaller folder." There, renaming a file to a longer name that no longer fits is refused with the same message, and the file keeps its name.
- When a refresh, or folding a folder, takes away the row at the top of the Explorer's view, the next row in view that is still there stays where it was. Before, the rows moved up. If the selected item goes too, the view still moves with the selection.
- A folder of 200,000 files opens in about 2 s, and the window keeps responding meanwhile. 300,000 items with names of about ten characters take about 36 MB of memory; longer names take more. After a refresh that changed a folder of 100,000 files, updating the tree holds the window for about 3 ms, where it took 5.
- Since 0.2.0-beta.80 large folders open much faster, but one whose first item is an empty folder that never held anything could still open as slowly as before. It now opens as fast as the others.
- The rest is test tooling: a timed run and a measurement of the Explorer at its new limit; the test builds report how long updating the Explorer's tree holds the window; and the timed runs also say when a result was ready, and do not judge how long it took to reach the screen while the display was asleep.

## 0.2.0-beta.82

- An open file follows its file on disk. When another program changes the file and your tab has no unsaved changes, the tab shows the new text by itself, a moment after the other program stops writing. Your selection and your place in the text stay where they still fit. If GeppIO cannot open the new content (it is no longer text, or it passes 1 MiB), the tab keeps its text and says why.
- When your tab has unsaved changes, it keeps them and says that the file changed on disk. Saving is refused, as before, but now the message shows when it happens, or when you go to that tab, instead of when you save. The message goes away by itself if the file gets its earlier content back, or if it comes to hold exactly the text of your tab. Until then the tab keeps its text even if you undo your changes; "Reload from disk" shows the text of the file.
- When an open file is deleted, its tab stays with its text and says that the file is no longer on disk. "Save as" can then write it in the same place, which was refused before.
- A file that another program saved again with the same content no longer makes your save fail, once GeppIO has looked at it, a moment later.
- A file that is stored online and is not on this computer is not downloaded because of this: its tab stays as it is.
- When a tab takes a new text by itself, its undo history starts again, folded blocks open and any extra carets go away, as with "Reload from disk". The message "File reloaded from disk" goes away when you switch to another tab.
- Known limits: while a file is open, the folders that contain the project folder cannot be renamed, nor, for a file outside the project, those that contain the file's own folder. What a program writes to a file that it keeps open, and changes on a drive that does not report them, show when you come back to the window.

## 0.2.0-beta.81

- Nothing changes in what you see. GeppIO's code can now be told when something changes inside a folder, but no part of the application uses it yet.

## 0.2.0-beta.80

- Large folders open and refresh much faster in the Explorer: reading a folder of 20,000 files takes about 0.13 s; before, it took about 1.2 s. A folder kept by a cloud program, or on a drive that does not support the faster way, can take as long as before.
- A folder that lists in less than 0.2 s no longer shows "Listing… N items" with Stop, which would only flash, nor the count at the end.
- When another program replaces a folder, or turns it into a link, at the very moment the Explorer, the project search or Quick Open goes to list it, GeppIO now refuses it at once. Before, it read the names in the other folder first and then discarded them.

## 0.2.0-beta.79

- After Stage or Unstage, you can type, save, use the Explorer and close the window as soon as GeppIO has written the repository's index. Before, all of that also waited for the check of the project that follows. In a project of 100,000 files, the window is free after about 6.0 s instead of 9.4 s.
- During that check the rows of the Git panel stay dimmed, since they are from before the action, and the tooltip of Stage and Unstage asks you to wait for Git. A save starts the check again, but not once 30 seconds have passed since it first started: then the panel says that the index was updated and that the new query failed, and waits for "Refresh Git". A check that fails because other programs change files is tried up to three more times.
- When a project does not fit in the 15 seconds of a Git operation, or in a Git limit, a save no longer checks it again. The message stays until you use "Refresh Git" or "Refresh tree", open the project again, or save, create or rename a `.gitignore` in GeppIO. Each of these checks the project once.
- A check that GeppIO starts by itself after a save, and that does not end in 15 seconds, no longer removes the rows of the Git panel the first time.
- A replacement in many files now checks the whole project once, at its end, where a check of the whole project is needed. Before, each replaced file started one.
- Stage and Unstage are no longer offered for a file when the repository's index has its name, or the name of a folder it is in, in another letter case, or has a file in place of a folder or the reverse. The action's tooltip says why. Before, the action could fail with the message that the outcome was uncertain, or leave names in the index that cannot exist together on the disk, after which GeppIO refused every action in that project.
- The limit of 32 MiB for the names in a project's Git state now also counts the names of the changed files and a fixed amount for each folder with changes. When the counted changes are in too many folders (about 140,000 with short names, nested ones included, and fewer with longer ones), the project shows the message that a Git limit was exceeded, which does not name this limit.
- The rest is test tooling: the recorded results of the application cases number the changes, the commits and the files of a commit in the Git panel by the order they are shown in, so they no longer depend on how many times GeppIO asked Git.

## 0.2.0-beta.78

- A project with more than 512 changes now shows its Git state. Before, it showed the message that a Git limit was exceeded, which no longer names 512 changes. The Git panel lists the first 512 changes, conflicts first, and says how many there are; each group's title counts all of its changes. Up to 10,000 changes are counted. Beyond that the panel, the Explorer's Git line and the status bar say "more than 10,000", and the numbers of the groups and folders are those of the counted changes.
- The Explorer marks every counted change, also the ones that the panel does not list, and large numbers of changes are written with their digits grouped.
- Stage and Unstage are offered for the listed changes. Where Git's answer for one of them passes 8 MiB (about 50,000 changed files that Git tracks), it is refused with the message that a Git limit was exceeded, which does not name this limit. A project whose folders with changes have more than 32 MiB of names still shows that message instead of its state.
- With more than 10,000 changes, each save checks the whole project again instead of the saved file alone.
- Stage and Unstage of a tracked file no longer look for new files in every folder of the project. With the check of the project that follows, each takes about 9.4 s instead of 10.7 s with 100,000 files in 10,000 folders, and about 2.2 s instead of 2.4 s with 10,500 files in 1,500 folders. With few folders the time is the same.
- The message about the time limit now says that the operation did not fit in its 15 seconds, since Stage and Unstage can be refused earlier.
- The Git panel's error is announced to assistive technology with its text.

## 0.2.0-beta.77

- "Refresh Git" is faster, most of all in projects with many folders. In a repository of 1,000 files it takes about 0.12 s instead of 0.37 s; with 10,000 files in 20 folders, about 0.23 s instead of 1.5 s; with 900 files in 225 nested folders, about 0.25 s instead of 2.0 s; and with 10,500 files in 1,500 folders, about 0.5 s instead of 9.4 s. Other checks of the whole project gain about the same. Some ask Git more and gain less: the first one after the project opens, after Stage or Unstage, after a new commit, after a new folder appears and after a change to the ignore rules. So does every check of a repository that is on no branch, has no commit yet, has a sparse index, or holds a link that is not a tracked file. To find what is there, GeppIO now goes through each folder once, on several threads. It asks Git about the new folders it finds together in one question, and does not ask again about a folder while the rules that decide the answer are the same.
- The Git limit of 20,000 files and folders is now 200,000, and the message that a Git limit was exceeded says so. In a project of 100,000 files in 10,000 folders, "Refresh Git" takes about 3.4 s, a saved file about 0.1 s, and Stage or Unstage about 10 s, with the check of the project that follows it. An operation still has 15 seconds, and Stage and Unstage write nothing when fewer than 5 of them are left: at 180,000 files in 18,000 folders, a refresh takes about 6 s, and Stage is refused after about 11 s with the message about the 15 seconds.
- With hundreds of changed files, a check of the whole project no longer reads the rule files (`.gitignore`, `.gitattributes`) of the folders above them again. In a repository of 511 files, 510 of them new, "Refresh Git" takes about 0.3 s.
- Right before Stage or Unstage writes, GeppIO now compares the whole content of the repository's index with the one it checked. Before, it compared the files that the index lists.
- A link that Git ignores must now stay the same during a check, as the other links already had to; otherwise the check stops. A folder that is replaced by a link, or gets a `.git` of its own, while Git reads still stops the check.
- The limits of 512 changes, 256 KiB per text and 64 MiB of metadata are the same. The file and folder names of an index may now take 32 MiB together, instead of 16.
- The rest is test tooling: three new timed scenarios, one with 1,500 folders and two with 100,000 files.

## 0.2.0-beta.76

- "Refresh Git" is faster: in a repository of 1,000 files it takes about 0.37 s instead of 0.6 s, as GeppIO starts 3 Git programs for it instead of 8. In a repository of 900 files in 225 nested folders the gain is small: about 2.0 s instead of 2.2 s. Other checks of the whole project gain the same while Git, the repository's configuration and the current commit are the ones of the last check; the first check of a project, the first after a new commit, and those of a repository that is on no branch gain less. GeppIO now reads the repository's list of tracked files (the index) itself, asks Git for the branch, the commit and the changes at once, and does not ask again what Git already said while nothing that decides the answer changed.
- A project of 10,000 files now shows its Git state and its history, and its files can be compared and staged. Before, it showed the message that a Git limit was exceeded. "Refresh Git" takes about 1.5 s there. The limits themselves are the same, 20,000 files and folders among them.
- An index prepared to hide a staged change from Git no longer hides it from GeppIO. Git trusts notes in the index that sum up each folder, and skips a folder whose note matches the last commit. For the changes it shows, GeppIO now makes these notes itself from the files that the index lists.
- An index whose file and folder names take more than 16 MiB together is refused with the message that a Git limit was exceeded, which does not name this limit. Even a small index file can stand for that much.
- Stage and Unstage still check everything again before they write.
- The rest is test tooling: three new timed scenarios measure "Refresh Git", and the tests give each Git operation 180 s, so that a busy machine does not fail them. In the application the limit is still 15 s.

## 0.2.0-beta.75

- Creating a file or a folder, or renaming a file, no longer reads the whole folder again before and after, when nothing else changed the folder since the Explorer listed it. This matters in folders of thousands of files, where a creation waited for two listings and a rename for three. A file you save in the folder counts as a change: the next creation or rename there reads the folder again first.
- When you ask for a name that a file made by another program already has, GeppIO refuses it as before and now also shows that file in the tree. Before, the message came, but the tree did not show the file.
- An open file that you rename in the Explorer stays marked in the tree as the open file. Before, the mark went away with the rename.
- When a rename is refused, the message now asks you to check only the link and the permissions. Before, it also named a program that GeppIO does not use to rename files.
- When an open folder cannot be read again after a creation or a rename, the tree now shows the new or renamed item all the same, with the message that the tree could not be refreshed.
- Known limits: what another program changes in the folder at the very moment GeppIO creates or renames something there may show only after a refresh. On a drive that does not keep the time of a folder's last change, the folder is still read before and after.
- The rest is test tooling: a new timed scenario creates and renames files in a folder of 20,000, and two terminal tests wait for the shell's text instead of a fixed time.

## 0.2.0-beta.74

- Nothing changes in what you see. GeppIO now uses GeppUI 0.1.1, whose components look and behave the same.
- The repository checks now refuse code of GeppUI's libraries that lies outside each library's own folder, where the libraries' rules would not read it: a build script, a macro crate, a program or a library built from another file; a `path` attribute, an `include!` or a file included from elsewhere; a folder the checks skip (`target`, `.local` or `.git`) and a Rust file whose extension is not written `.rs`.
- The checks also refuse assembly code (`global_asm!`), which needs no `unsafe` word and can read a file from anywhere, outside the two places that may hold `unsafe` code: the platform crate and the plugin engine's module.
- In every Rust file, the checks refuse what the compiler would read in another way than they do: a first line that is not Rust, a character outside ASCII in the code and a crate of another edition of Rust than 2024. They also read correctly a string right after a name that ends in `r`, and an escape with `_` among its digits. In a `Cargo.toml` they refuse what they do not read: a quoted key, in an inline table too, a string over several lines and one with an escape other than `\"` and `\\`.

## 0.2.0-beta.73

- After Ctrl+S, the letter beside the saved file in the Explorer and its line in the Git panel are up to date in about 0.1 s in a repository of 1,000 files; before, it took about 0.6 s. In a repository of 900 files in 225 nested folders it also takes about 0.1 s; before, about 2.3 s. GeppIO now asks Git about the saved file alone and starts one Git program for it, instead of 8 in the first repository and 12 in the second (with `reftable` references, the first save after the project opens starts one more). The same goes for a file written by "Save as" or by replacing in the project, and for one created or renamed in the Explorer.
- GeppIO still checks the whole project when the project opens, when you refresh, after Stage and Unstage, and after a save when the file alone is not enough. For example: the file is a `.gitignore` or a `.gitattributes`; the repository changed since the last whole check (a commit, another branch, a file staged by another program); or the file is part of a rename or of a conflict.
- What other programs changed in other files no longer shows after every save. A check of the whole project follows a save by itself only when the last one ended at least ten times as long ago as it took, so these checks take at most about a tenth of the time. "Refresh Git" and "Refresh tree" show such changes at once, as before.
- A save or "Refresh tree" no longer waits for a check of the whole project that is already running: that check stops. After a save, the file's answer comes first and the check then starts again, unless it had followed an earlier save by itself (during a project's first check there is no result yet, so the whole check starts again at once); "Refresh tree" starts a new one.
- While GeppIO asks Git about the saved file alone, the Git panel does not dim and nothing in it moves; a click on a file, on Stage or on Unstage does nothing in that moment. The panel's lines still dim while a check of the whole project runs. The Explorer's Git line and the Git item in the status bar keep their text during every check, and say that Git is being queried only while there is no result to show.
- Creating a folder, or creating or renaming a file under a name that the Explorer refuses, no longer makes the Git history load again.
- On a disk that does not number its files, the Git check could pass over a folder it had not looked at, where Git could find another repository. It now stops with a message.
- A repository with so many tracked files that Git's listing of them passes the output limit (about 10,000 in the timed case) still shows the Git size message, after a save too.

## 0.2.0-beta.72

- A file opens again from the Explorer after you save it. Before, a click on it said that the folder or item had changed until you refreshed the tree, even with the file's tab open, and the file could not be renamed there.
- Renaming a file to a name that another file had moments before is confirmed, and its open tab follows it. Before, the file was renamed, but GeppIO said that the change could not be confirmed.
- An open file that you rename in the Explorer is still shown as a file of the project. Before, it became a "Single file" when it was renamed, and so did a file saved with "Save as" into the project while the Explorer was listing a folder.
- Saving a file that you opened or reloaded just after another program deleted and wrote it again, as when you switch branches, is confirmed. Before, the save reached the disk, but GeppIO said that the final content could not be confirmed and refused to save the file again until you reloaded it.
- Replacing matches in the project no longer refreshes the Explorer at the end, unless the result of a file is in doubt. The Explorer already knows the files that GeppIO replaced; what another program changed meanwhile shows at the next refresh.

## 0.2.0-beta.71

- The Explorer takes much less memory. With 100,000 items open, the timed test build of the application uses about 106 MB; before, it used about 198 MB. What an item takes no longer grows with the depth of its folder.
- A folder of very long names, or in a project very deep below its drive, opens in the Explorer whenever its items fit in the limit of 100,000; before, one that took too much memory showed "This folder is too large for the Explorer. Open a smaller folder."
- The rest is test tooling: a new application case creates, renames and refreshes files in the Explorer.

## 0.2.0-beta.70

- Opening a project whose repository was prepared to stand for billions of files, or saving a file in it, no longer takes the computer's memory: each Git command GeppIO runs may reserve at most 1 GiB, and past it the check stops with the Git limit message. Before, Git could take gigabytes until the check was stopped, after up to 15 seconds.

## 0.2.0-beta.69

- After Ctrl+S, the changes of a repository of 1,000 files are up to date in about 0.6 s; before, it took about 3 s. The Git check made when such a project opens takes about 0.7 s; before, about 8.2 s. Git now reads the repository's history where it is, instead of a copy made for each check.
- Opening a prepared project could make Git contact an address named inside it, and no longer does: Git followed what the folder of a submodule says of its repository, which can be a network folder, although its result was never shown. Git no longer opens a submodule's folder, or anything that stands in its place. Where a folder with a repository of its own only passes for a submodule's, or is hidden in another way (by a prepared Git index, for example), the Git check stops with a message before Git looks there.
- Repositories whose objects pass 64 MiB, or 20,000 files, show their changes, comparisons and history like any other; before, the Git size message showed. A repository with so many tracked files that Git's listing of them passes the output limit (about 10,000 in the timed case) still shows it.
- Stage and Unstage work in a repository whose objects Git packed with the files it makes to read them faster (a reverse index, a commit graph, a multi-pack index, bitmaps), as Git leaves a repository after a clone or its own upkeep. Before, the Git metadata message showed and nothing was written.
- A repository cloned from a folder of the same disk works. Its object files are shared with the original's, and before each such repository showed the Git metadata message.
- Files of the project whose paths pass 260 characters are read by the Git panel.
- A link or a junction in the repository's object folder, a file there under a name GeppIO does not know (a stray file in its `pack` folder is left alone), or a pack of a partial clone shows the Git metadata message in every Git action; before, some of these stopped only Stage and Unstage. A comparison, Stage or Unstage that finds a stored content that is not the one its name stands for (a damaged repository) shows the same message; before, that content was shown, or could be staged.
- The first Git check in a window starts one more short Git program. Stage and Unstage of a changed file start three to five more, and of a new or deleted file two at most. They prepare the change in a private folder, so nothing in the repository's object folder is touched before the write. A Git check of a project with a submodule's folder in it starts two more.

## 0.2.0-beta.68

- Nothing changes in what you see. The library that will run plugins moves to its security patch release 48.0.12, which fixes three vulnerabilities published on 2026-12-17. The plugin engine's module, built again with it, is byte for byte the same. The application does not contain that library yet, so it was not exposed.

## 0.2.0-beta.67

- Nothing changes in what you see. The checks of the plugin engine's module on GitHub now check GeppUI out beside GeppIO at the recorded commit, as the other checks do: its tool builds against the whole workspace, which takes the libraries from GeppUI. The checks of 0.2.0-beta.66 failed there for that reason, so 0.2.0-beta.66 has no pre-release; this version carries its changes.

## 0.2.0-beta.66

- Nothing changes in what you see. GeppUI's component libraries and the example program that uses them now live in their own repository, `GeppLabs/GeppUI`, with their own version line (0.1.0). GeppIO builds the libraries from a GeppUI folder beside its own, `../GeppUI`, at the GeppUI commit it records in `xtask/geppui-commit.txt`.
- Building GeppIO needs that folder: clone GeppUI beside GeppIO and check out the recorded commit. The repository checks confirm it (the recorded commit, no uncommitted change, the same UI framework release, GeppUI's repository) and keep checking the libraries' rules on GeppUI's files; CI checks GeppUI out at the recorded commit beside GeppIO and confirms that the commit is on GeppUI's `main`.
- The guidance for agents names GeppUI's repository beside GeppIO's: a change to the libraries is delivered in GeppUI first, then recorded here, and the repository checks confirm the guidance names both.

## 0.2.0-beta.65

- GeppIO works with Git 3: any Git 3 release is accepted, and Git 2 from 2.45 on. Git 2.40 to 2.44 and Git 4 or later now show the Git version message, which names 2.45 as the minimum instead of 2.40.
- Git repositories whose references are kept in `reftable` work as other repositories: the Explorer's letters, the Git panel's changes, comparisons, the history, Stage and Unstage, in either object format. This includes the repositories Git 3 creates by default, with SHA-256 objects and `reftable` references. Before, such a repository showed the Git configuration or metadata message.
- Git itself now reads the current branch and its commit, in every repository. A current branch that points to another branch reads and shows the branch it points to, as Git does, in the Git panel (which showed the Git metadata message since 0.2.0-beta.63) and in the history (which always showed it). A branch file that holds its commit in uppercase, or followed by a space and more text, reads as the commit Git takes from it; before, the Git panel showed the Git metadata message since 0.2.0-beta.63, and the history always did.
- A repository whose `packed-refs` file is not laid out exactly as Git writes it now shows the Git metadata message in the Git panel and the history, whether or not the current branch is packed. For example: a row named with the other object format's length, a first line that is not Git's `# pack-refs with:` header, a comment or an empty line after it, a last line without a line break, a reference name with a space or a control character, a peeled line that does not follow its reference, or rows out of the order the file declares. Before, when the current branch was packed, Git could miss it, take it for one without commits and list every file as added, and a SHA-256 repository with a row of the other length said Git could not be queried; when the current branch was not packed, most such files were read as usual. A current branch or detached commit that Git cannot read, a `HEAD` that names neither a branch nor a commit, and a current branch or detached `HEAD` that names a tree or a blob (Git's objects for a folder and a file) instead of a commit show the same message; before, Git was left to read the last. A current branch that names an annotated tag now reads as the tag's commit, as Git reads it; before, its history showed the Git metadata message.
- The history's next page, a commit's details and a comparison from the history say that the folder or the Git query changed when any branch, tag or other reference changed since the history was read; before, only the current branch (or, when it was packed, the whole `packed-refs` file) counted. A Git check that meets a `reftable` update in progress says the same.
- Each Git check of the project, each history read, Stage and Unstage start two more short Git programs, which read the current branch (four on a branch without commits).
- The rest is test tooling: the test repositories name their reference format, and the SHA-256 application case runs on a repository with Git 3's defaults, SHA-256 objects and `reftable` references.

## 0.2.0-beta.64

- Stage and Unstage work in Git repositories of the SHA-256 object format as in other repositories: a modified, new or deleted file, and an empty file created or deleted. Before, each change there said that special indexes do not allow the action.
- Before Git reads a repository's index, GeppIO checks that the index belongs to the repository's object format: by its checksum, or by its entries when it was written without one. An index of the other format, or one whose checksum does not match its content, now shows the Git index message; before, Git could misread it and show wrong changes.
- Stage and Unstage write only when the Git that GeppIO runs reads the repository's object format (otherwise the Git configuration message shows), and when the repository's configuration and index are still the ones the action was prepared from (otherwise the Git index message, or the message that the folder or the Git query changed). The patch they apply must have exactly the shape of one file's change and name exactly its two versions. In each case nothing is written.
- When Stage or Unstage is refused because of the repository's object folder (for example after Git packed its objects with their extra files), the Git metadata message now shows, and a refused patch or index shows the Git index message; before, both said the working tree held an unsupported file or name. A repository whose `index` is not a plain file, or whose `HEAD` or `packed-refs` is a folder, shows the Git index or metadata message before Git runs; before, Git was asked to read it.
- The rest is test tooling: the SHA-256 application case also stages and unstages a file.

## 0.2.0-beta.63

- GeppIO reads Git repositories of the SHA-256 object format, GeppIO's own included: the Explorer's letters, the Git panel's changes, comparisons and the history work there as in other repositories. Before, such a repository showed the Git metadata message. Stage and Unstage are not offered in it yet: each change says that special indexes do not allow the action.
- Every object name GeppIO reads from a repository must have the length of the repository's format, and Git never fetches a missing object for GeppIO. A current branch or detached commit named with the other format's length now shows the Git metadata message; before, Git could list every file as added.
- A current branch that points to another branch, or whose file holds anything but its commit's name in lowercase, now shows the Git metadata message too, until a later version lets Git read the branch; before, its changes showed. The history already refused it.
- The rest is test tooling: the test repositories name their object format, an application case covers a SHA-256 repository, and a timed run measures a save to its Git result in one.

## 0.2.0-beta.62

- Nothing changes in what you see. GeppIO's repository now has a SHA-256 history: `GeppLabs/GeppIO` holds every version with new commit ids, and the earlier history up to 0.2.0-beta.61 stays read-only in `GeppLabs/GeppIO-legacy`. The guidance for agents and the Git documentation name the new repository, and the repository checks confirm it.
- The agents' settings now refuse a push whose arguments contain a colon, such as one that deletes a branch on GitHub or writes to another branch. Before, that rule matched nothing.
- The performance baselines name the commits by their new ids, and the recorded size of the release executable is the one the checks measured for 0.2.0-beta.61: 24,121,856 bytes.

## 0.2.0-beta.61

- The Explorer opens folders of any size whole: a folder with more than 512 items no longer shows "Explorer limit exceeded". Listing a folder is faster.
- The Explorer shows at most 100,000 items at a time. A listing that would pass it stops and says "The Explorer shows at most 100,000 items. Open a smaller folder." Creating a file or folder at that point says the same, before anything is written.
- A folder 32 levels below the project folder says "The Explorer lists folders up to 31 levels below the project folder."
- A folder whose items would take more memory than the Explorer allows (very long names, or a project folder very deep below its drive) says "This folder is too large for the Explorer. Open a smaller folder.", and so does creating an item there, before anything is written.
- The Explorer's counts are written with the language's digit grouping: "Listing… 4,096 items" in English, "Listando… 4.096 itens" in Portuguese, and the same in the count said when a listing ends.
- While a project folder you just opened is listing, its progress ("Listing… N items") and Stop show on the line under the tree.
- An item removed while its folder is being listed is left out of the listing instead of making the whole folder fail. A folder that names the same item twice, as some network folders and folders provided by other programs can, is refused as not supported.
- A file's rename pencil now shows on the row under the pointer, as intended, and not only on the selected row.
- The rest is test tooling: timed runs of a folder of 20,000 files (its listing and its scroll) and of the memory with about 25,000 and 100,000 items, and measurements run on demand of a listing's time per item, the memory per item and the memory while a folder of 200,000 items lists.

## 0.2.0-beta.60

- Nothing changes in what you see: an intermittent failure of the checks, in the test that moves a widget by keyboard and then clicks Undo, is fixed. Tests that open windows in English and in Portuguese at the same time no longer change each other's interface language, the application's tests open their windows in Portuguese on every machine unless a test asks for English, and a click or a drag in a test whose target moves away, goes or takes no room just before the press now fails and names it.
- A pushed tag no longer runs the checks again: a pre-release is tagged only on a commit whose checks on `main` passed.

## 0.2.0-beta.59

- Git's letters in the Explorer and the lines of the Git panel stay while Git checks the project again after a save, a change made in the Explorer or Refresh Git: the new result replaces them in one step. Before, they disappeared until Git answered.
- While that check waits to run, a change's Stage and Unstage buttons and its comparison wait for it too, and come back with the new result. Opening another project still clears the previous project's letters at once, and a check that fails still shows its message in their place.
- The rest is test tooling: the timed runs measure a save to the Git result that follows it, in repositories of 1,000 and 10,000 files, and a file opened from the Explorer to its first frame with the text, at 64 KiB and 1 MiB; the test state says how long each phase of a Git check took and how many Git programs it started; the test channel times the frames since its last input and when a document's text or a Git result first showed.

## 0.2.0-beta.58

- The Explorer can show the progress of a long listing: from 4,096 items on, a line under the folder counts the items listed so far ("Listing… N items") next to a Stop button. The Explorer lists at most 512 items in a folder for now, so this line does not show yet.
- Stop ends the listing within a moment and changes nothing in the folder it was listing: a folder opened for the first time stays closed, and the line under the tree says "Listing stopped." The listing appears whole and sorted when it ends, so no item changes place while it runs.
- Closing the window stops a listing in progress, and a restoration of the previous project that is still looking up its files. A refresh that is stopped keeps the folders it had finished.
- When a listing that showed its progress ends, the line under the tree says how many items it listed, and a screen reader hears it.
- In the component library, a tree can show one child added under a node, or take one away, asking its host about that child alone.

## 0.2.0-beta.57

- The Explorer keeps the item under its cursor in view when the tree gets shorter: an item you create no longer ends up just below the view when the Git line above the tree grows a moment later.
- In the component library, a list or a tree can keep the row under its cursor in view when it gets shorter, scrolling only as far as that needs.
- The rest is test tooling: the Explorer's timed scenarios follow the tree's own scroll position, a new one scrolls it with the pointer resting on its scroll bar, the test channel's scroll can leave the pointer resting elsewhere in its window (a resting point outside it is refused), and the test state lists the Explorer's first 256 items.

## 0.2.0-beta.56

- The Explorer draws only the rows on screen and a few more, however many items its folders show, so scrolling a large tree costs the same as scrolling a small one. Its limits stay as they were, and so does its look.
- One press opens a file, or opens or closes a folder, as soon as the button goes down. Space still opens a file or opens and closes a folder, and each level is still indented by 12 pixels.
- New keys in the Explorer: Page Up and Page Down move a page; Ctrl+Home and Ctrl+End go to the first and last item; typing the first letters of a name jumps to it; a held Enter acts once.
- A press on a folder's triangle opens or closes the folder and does nothing else.
- The Explorer's scroll bar is the one the lists use, and it is always there.
- With a screen reader, the Explorer's tree keeps the focus and announces the item under its cursor as its current item, which is also the selected one (the open file keeps its highlight); items far outside the view are not in the accessibility tree, and each item says its place among its siblings. An empty folder's line and a folder's refused listing are items of the tree; the arrow keys pass over the empty folder's line, and Enter on a refused listing tries it again.
- Creating or renaming an item scrolls it into view.
- In the component library, a tree's host can style each row as a whole, draw a row across the whole row, have the cursor and type-ahead pass over rows that only tell something, give rows the height of their content, and choose the colour of the triangles; a second tree can show the same rows with its own scroll and cursor; a list or a tree can be drawn inert (no focus, keys or presses, but it scrolls) or locked (no input at all). A tree's hierarchy (its nodes' children) is a trait of its own. Rows measured at the usual height no longer cost a pass over every row when the rows change, and a tooltip can show without easing its hover.

## 0.2.0-beta.55

- Nothing changes in what you see.
- The component library's tree tells its host after each time it folds or unfolds an item, by a key, a click or its triangle, and the host can fold or unfold an item by its key, so the host's own record of the open items and the tree's stay the same.
- A host can list a folder's contents only when it is opened and hand them to the tree once it has them. The tree then asks the host only about that folder's items; finding the folder and moving the rows after it are done in memory, at a cost in proportion to the rows shown. The cursor and the rows on screen stay where they were, and the tree forgets the open state of items that went.
- The tree can also, when its host asks: open an item or fold and unfold it with a single click; let Space do what Enter does, through a key binding the host can change (Ctrl+Space then types the space of a name being typed to jump to a row); indent each level by the host's own amount, and keep a minimum width for each row's content in a narrow tree by shrinking the indentation of deep rows; give each row a description that assistive technology reads after its name; and answer that jump by name from the host's own index of names. Without the host asking, the tree behaves as before.
- In the component library's lists and trees, a key or a click that comes after the host changed the rows and before they are drawn again acts on the row it was meant for.

## 0.2.0-beta.54

- Nothing changes in the application.
- Each delivered version is published on GitHub as a pre-release: the tag `v<version>` on its commit, with the notes of its entry here. `scripts/release.sh <version>` publishes it once the checks of that commit have passed, and refuses a version that is not on the main branch, whose checks did not pass, or that is already released. A pre-release carries no file.
- The stored formats, the plugin API and the plugin manifest become a stable contract from the first release the owner marks as stable. A public repository and its pre-releases do not make them stable: through the whole beta they may still change without migration.
- `SECURITY.md` says how to report a security problem privately, which versions receive fixes during the beta, and what counts as one.

## 0.2.0-beta.53

- Nothing changes in what you see.
- The Explorer's tree is no longer copied whole for search, Quick Open, the terminal and the project reports: the copy of the folder grant those features take carries only the project folder, which they revalidate exactly as before, and it refuses anything below it.
- Starting an Explorer operation no longer copies every listed entry: a copy of the Explorer's state shares the folders' listings, so its cost follows the number of listed folders.
- The Explorer's state can be read by index, folder by folder, with a revision that changes exactly when the rows of the tree change; the tree on screen does not use it yet.

## 0.2.0-beta.52

- Nothing changes in the application.
- The timed runs also scroll the Explorer at 1,024 and 2,048 entries besides its 4,096, so its cost can be followed as the list grows; a scrolled list's run notes how many elements the frame recorded, or that it recorded more than it keeps.
- `tests/perf/baselines.json` records the memory baseline of the owner's machine class: the private bytes of the empty Workbench and of GeppIO Code with a project and two 1 MiB documents, at rest, on the optimised test build, with their difference, the date, version and commit they were taken on, and the conditions under which a later measurement can be compared with them. The release executable's recorded size stays in `xtask/release-size.txt`, which the file names. The timed runs do not compare with the baseline yet.

## 0.2.0-beta.51

- Nothing changes in the application.
- The test runner can time the application: `scripts/uitest.sh perf` runs the timed scenarios of the performance budgets on the optimised test build, on the separate desktop, and prints a table of each scenario's samples (the 50th and 95th percentiles and the largest), the frames each input drew and those the application drew of its own accord. Typing in a 1 MiB document (also with the find widget open and at 1,000 carets), scrolling the Explorer at its 4,096 entries and the project search at 1,000 results, dragging a widget, the start to the first paint, the memory at rest and the frames drawn in 10 seconds at rest (with reduced motion on and off, and in GeppIO Code with a project) are measured; the scripted terminal output and the start with a remembered project are listed as not yet measurable.
- The whole result, with the processor, memory, power plan, display refresh rate and scale and load of the machine, the build, its commit and changed files, and each launch's conditions, is kept in `.local/perf/`; neither it nor the console shows a folder of the machine. A scenario over its budget runs once more and both runs are kept; the command reports budgets and never fails on one. It refuses to run on an optimised build older than the files it was built from, or without the automation channel.
- `scripts/uitest.sh` starts the system's command interpreter by its full path, and after a run that timed out it ends only the test builds and the runner, each by its exact path.

## 0.2.0-beta.50

- Nothing changes in the application.
- The serialization library moves from 1.0.229 to 1.0.230, its next patch release: its publisher withdrew 1.0.229 and the dependency policy refuses a withdrawn version. The new release has the same dependencies; it raises the minimum compiler version it declares, which the project's compiler already meets, and its derive generates one attribute fewer. The tests and the application cases pass unchanged.

## 0.2.0-beta.49

- Nothing changes in the application.
- The repository's size check no longer counts test files, whatever their name: `tests.rs`, `tests_<name>.rs`, `<name>_tests.rs` and every file under a `tests/` folder. So that a test name cannot hide code that ships, it refuses such a file, and a `tests/` folder that is a module, unless the parent module declares it right after `#[cfg(test)]` (or `#[cfg(all(test, ...))]`).
- A test module declared near the top of a file no longer ends that file's count: a `#[cfg(test)]` line ends it only when what follows is not a module declaration. Thirteen files count more than before, none above the limit of 800 lines of code, and twelve test files not named `tests.rs` are no longer counted.
- The module rules make 500 lines of code a target and 800 the limit: a file between the two is listed in its delivery with its one responsibility, and a file is never split only to pass the count.

## 0.2.0-beta.48

- With reduced motion on, the caret of a text field no longer blinks: it stays shown, as the caret of the code editor already did.
- While the GeppIO window is not the active one, the caret of a text field or of the code editor stays shown without blinking, and it blinks again when the window is the active one again. GeppIO no longer wakes up twice a second for a caret in the background.

## 0.2.0-beta.47

- Nothing changes in the application.
- A test of the automation channel's scroll step no longer depends on the machine's language: how far the widget catalog overflows follows how its texts wrap (40 pixels in Portuguese, 25 in English in the test's window), and the test assumed the larger. It now runs in both languages and scrolls by a step inside the room each one leaves.

## 0.2.0-beta.46

- Nothing changes in the application people run: no screen, text or stored file differs, and the released executable holds none of what follows.
- The test build of the application can also be built optimised (`--profile perf`, into `target/perf/`): the released build's code with debug assertions and the test-only automation channel, for timed measurements only. The repository checks admit this profile and the existing test profile as the only extra ones, allow nothing else in either, keep debug assertions out of the released and development profiles, and refuse either test build as a release.
- The automation channel can measure: it times a keystroke, typed text, a scroll step or a step of a pointer drag together with one draw of the window, reports how many frames the window painted, how long the application took from its start to its first paint, and how much memory its process uses. Every count and distance in a request is bounded, a measurement stops after 60 seconds, and a measurement that succeeds answers with numbers only.

## 0.2.0-beta.45

- GeppIO no longer wakes up twice a second for every text field and every open editor while nothing needs it. It used to keep one timer for each of them, focused or not, eighteen in a window with nothing open; now one timer blinks every caret, and it runs only while a text field or an editor with the focus shows a blinking caret.
- Nothing else changes on screen. One timing does: a caret hides and shows 500 ms after the focus arrives, an edit or a caret move, on time; before, that change could reach the screen up to half a second late.
- A view test can hold a view to "at rest but for the timers it names", by their due times, and can let time pass without redrawing the window, to see what a view draws by itself. The application's tests now check that the Workbench and GeppIO Code with a project and two documents arm nothing at rest but the project memory's tick.

## 0.2.0-beta.44

- Nothing changes in the application.
- A view test can count the work a view does instead of timing it: whether the view is at rest (no task queued, no timer armed, no frame asked for), the frames it asks for, the timers it arms, the lines the text system really shapes, and what a view counts itself, such as its renders and the rows it builds. The counts are the same on every machine and read no clock, and none of it is part of the application people run.

## 0.2.0-beta.43

- Nothing changes in the application.
- The runner of the application cases waits for the target of a click or a hover to be on screen, for at most 15 seconds, as it already waited for a disabled target: a step could look for an element one frame before the window drew it, and fail a case that was right.

## 0.2.0-beta.42

- What the application shows does not change, and every stored file is read and written as before. Nothing in the application runs plugins yet, and the application does not use the plugin host or the plugin engine.
- A plugin's own data can now be kept on disk: one file per installed plugin in the `plugin-data` folder of GeppIO's data folder, named only from the plugin's identity, read strictly once per run when the plugin first starts, and written in the background, atomically and only when it changed. A file GeppIO cannot read is kept as it is and never written over; the plugin then finds its data unavailable for that run and goes on, and the problem is reported. A plugin's file is written at most once every 5 seconds (every 30 seconds above 128 KiB of data) and every change is written as GeppIO closes. Uninstalling keeps the file unless the person asks to remove it, and only the same installation finds it again; an update that makes it another publisher's plugin leaves the earlier data untouched.
- The background writer of the data folder can also write files inside its folders, each still coalesced and reported on its own; a failure of a plugin's data never shows the editor's save messages.
- The plugin engine's precompiled module is about a tenth smaller (3,227,216 bytes): it no longer carries the map from machine code back to the module, which nothing used.

## 0.2.0-beta.41

- What the application shows does not change, and every stored file is read and written as before. Nothing in the application runs plugins yet, and the application does not use the plugin engine.
- The plugin host keeps two clocks: one that only moves forward, for everything it schedules (timers, deadlines, idle time, rates, the time share), and the time of day, only for when grants expire and for what a plugin and the person see. Setting the computer's clock forward or back suspends no plugin and fires no timer in a burst.
- Plugin code runs only in the host's pump, which returns at a deadline and gives each plugin a limited number of turns, so no plugin can hold the host past one event's budget. Every plugin sees the same time of day through one pump.
- The host measures each plugin's work itself, to the microsecond, starting a plugin included, and keeps the time share per plugin, so restarting a plugin does not give it a fresh share and many short calls cost a plugin only what they took. A plugin whose event ran past its budget while the computer was busy or asleep, without computing for at least half of it, ends that event without counting as a failure.
- A plugin's 5 seconds to start count only the time in which GeppIO owed it nothing, so a plugin waiting for its time share, or behind other plugins' work, is never failed for the wait.
- Test plugins written in plain JavaScript now prove the plugin model end to end through the real host and engine: background timers and own data, sharing only with both declarations and the person's grant, chains of calls to protected features, revocation in the middle of a call, the four kinds of excess, updates, and a hostile plugin that never gets on the path of the host's frame.

## 0.2.0-beta.40

- What the application shows does not change, and every stored file is read and written as before. Nothing in the application runs plugins yet, and the application does not use the plugin engine.
- The plugin engine runs plugin code behind the plugin host's runtime seam: a plugin's JavaScript is turned into bytecode by an instance that only parses it, kept in memory for the next start, and run in an instance of its own with the `geppio` global the plugin API describes (its own data, log lines, timers, calls and events between plugins), frozen before the plugin's code runs.
- Each instance has its memory capped and each delivery its time: growing past the cap or computing past the event's budget ends the instance at once, as one of its plugin's failures, whatever its code tries; it is never reused, and other plugins and GeppIO go on. A plugin's code cannot compile source, import a module or see more of the clock than the time of day in whole milliseconds, the same through one delivery.
- A plugin that does not compile, or throws while it starts, fails to start, with its own text. Log lines past 100 in one delivery, a value GeppIO would refuse and a message too large are refused inside the plugin, with the error the API names.
- Each plugin instance has random seeds of its own, from the system's generator, so no plugin can predict another's hash tables or its `Math.random`; stack traces cannot be hooked, and no module can be imported by any name.
- The engine runs code only on a thread with stack enough for it, and wakes nothing while no plugin code runs.
- A turn that drops more than a thousand log lines past its allowance is a flood, like any other turn past its bounds.

## 0.2.0-beta.39

- What the application shows does not change, and every stored file is read and written as before. Nothing runs plugins yet, and the application does not use the plugin engine.
- The plugin engine exists in part, as the crate `geppio-plugin-engine`: the JavaScript engine compiled once to a WebAssembly module, precompiled when the repository builds it, embedded and pinned by its SHA-256. Only that module is ever loaded: any other bytes are refused before anything reads them as machine code, and a build that would embed another one fails.
- A plugin's code is turned into bytecode by an instance that only parses it, and runs from that bytecode in an instance of its own with its memory capped; there it can compile no source (`eval` and every `Function` constructor throw) and import no module.
- The engine's module is rebuilt from its sources with a pinned C compiler (`scripts/engine.sh`), the same byte for byte wherever it is built; the checks rebuild it on every change, in a job of their own that runs beside the others, and compare it with the one the repository holds.
- The repository checks keep any compiler out of the application, let the platform crate reach only the WebAssembly runtime, let the engine module's own unsafe code compile for WebAssembly only, and refuse a lockfile outside the workspace that still records an older version of its crates.

## 0.2.0-beta.38

- What the application shows does not change, and every stored file is read and written as before. Nothing runs plugins yet, and the application does not use the plugin host crate.
- The plugin host runs the life of plugin instances behind a seam that whatever runs plugin code will fill: it starts an instance when something needs it (a call, an event, a timer it set) or with GeppIO when its manifest asks, tells it its budgets as it starts, suspends it quietly after 30 seconds with no other work than its own timers unless it may stay in the background, and starts a new one on the next event with its data and timers intact. Stop ends a plugin at once and clears its timers; Pause and Disable also keep it from starting until it is resumed.
- A plugin that sends what the plugin contract never would, fails to start or does not start in time (5 seconds, or until it could take the answer to a call it waits for), uses more memory or computes longer than its budget, floods the host, or whose runtime fails, ends; three such failures within ten minutes suspend the plugin until the person resumes it, and how each instance ended keeps who brought what it was handling. A refused request only refuses that request, so no plugin can get another suspended. A plugin that computed 15 seconds within a minute waits for the rest of that minute; log lines past their limit are dropped and counted, never a failure, however many a plugin sends at once.
- A plugin's events reach the plugins that may receive them at GeppIO's next tick, from one shared copy, so emitting costs the same whatever the number of receivers; a plugin that consumes several plugins' events takes them in turn. What waits for one plugin is held at most 4 MiB, at most a quarter of it from one caller or one event route, and a plugin with more waiting asks nothing more until it took some. Timers fire by GeppIO's clock, no more often than their minimum interval and with at most one event waiting, and are checked again when they fire and when they are delivered.
- What a plugin does while it handles another plugin's call or event, after answering it or after awaiting a request of its own, counts as done for that plugin when a protected feature is reached. A call in flight that a grant for once alone still allows takes that grant.
- Uninstalling a plugin drops its log and keeps its own data unless the person asks to remove it; only the same plugin installed again with the same installation id finds it. A failure of the store of plugins' data answers the plugin with the host's storage code. A save of the grants that failed in the background in a way that may pass is written again after 1 second, then with twice the delay each time up to a minute; identical problems are reported once with a count, and the first report that the grants file could not be read is never lost.
- The repository checks keep the plugin host from reading a clock or reaching the environment, a process, the network or a standard stream, and let only its grants file reach the disk.

## 0.2.0-beta.37

- What the application shows does not change, and every stored file is read and written as before. Nothing runs plugins yet, and the application does not use the plugin host crate.
- The plugin host has its broker: everything a plugin instance sends passes one door, which reads it with that instance's own reader and takes the caller from the instance the host created, never from the message. A request is checked in a fixed order: its rate (a refused request counts too, and the rate is answered first), what the reader refused, the plugin's authority, the chain of plugins it acts for, its budgets, then whether the target runs. The plugin's own data, log and timers act only on the proof one request was authorized; a refused request spends no grant.
- Plugins call one another's commands and services: the provider sees the true caller and numbers only the calls it received, a command returns nothing in either direction (not even the provider's failure message), a provider's answer too large for its caller fails the call, and an answer after the call ended (answered, cancelled, past its deadline, revoked, or its provider gone) is dropped. A protected feature is reached through another plugin only when every plugin on the way holds its own lasting grant (a grant for once never serves through another plugin); a caller that stops waiting stays on the way until the plugin working for it answers; cycles and chains of eight plugins are refused.
- Plugins emit events to the plugins that consume them and may receive them, at most 16 waiting per consumer and event, the oldest dropped and counted. Under a policy without sharing, an event reaches nobody.
- A revocation, a declined change, advanced mode turned off, a changed policy or an uninstall ends at once the calls and event subscriptions that no longer count, a call made with a grant for once included; the saves that take authority away wait for the disk, and a save that fails, or a grants file that cannot be read, is reported for the application to show.
- A plugin's own data and log belong to its whole identity: a plugin of another publisher never finds them, and an installation id is never given to a second plugin. Updating or uninstalling a plugin drops its waiting events and its timers.
- A grant or advanced mode the hosting app's policy forbids is refused when it is given. Each plugin's activity log keeps its grant history apart from the decisions on its requests, which it records every one of, identical ones counted together.

## 0.2.0-beta.36

- What the application shows does not change, and every stored file is read and written as before. Nothing runs plugins yet, and the application does not use the new plugin host crate.
- The plugin host exists in part, as the crate `geppio-plugin-host`: the grants the person gives plugins, their advanced modes, each plugin's activity log and the check that decides what a plugin may do.
- A grant is per capability or per pair of plugins and endpoint, remembers the scope, the purposes and, for a pair, whether the endpoint was protected, as the person saw them, and who gave it (only the person, for now); it lasts once, for the session, or until revoked. A sensitive grant unused for 90 days ends, an advanced one unused for 30 days; a use never revives a grant that waits or has expired, and a time in the future (a clock set back, a forged file) is brought back to now. Advanced mode grants nothing by itself, and turning it off ends every advanced grant.
- The check allows a plugin only what its manifest declares, the person granted, its advanced mode permits, the workspace's trust permits and the hosting app's policy keeps, in the order the plugin contract fixes. A plugin without a grant gets the same answer whether the other plugin is installed or not. For a capability with a scope it allows the narrower of the granted and the declared scope and says which; a grant for once allows exactly one request.
- When an update changes the purpose of an item the person saw, that grant alone waits for the person to confirm it and counts as not given until then, even if the purpose changes back; the rest of the plugin goes on. A grant also waits when a manifest changed while GeppIO was not running no longer declares its item, or no longer protects an endpoint the person approved as protected. An update keeps grants only for unchanged items of the same publisher; one that adds or widens what the plugin may ask for turns its advanced mode off.
- Uninstalling a plugin ends every grant it holds or provides and its advanced mode; a plugin installed again, or loaded from a folder with the same id, starts with none of them, even if an uninstall was interrupted.
- A new stored format, `plugin-grants.json` (`geppio-plugin-grants`, version 1), holds the grants given until revoked and the advanced modes, read strictly and written through the data folder's writer and atomic file; a crash during a write leaves the previous file or the new one, a file that cannot be read is kept and never written over, and a write that its own reader would refuse is not made. Nothing writes it yet.
- The repository checks place the new crate in the model's layer, which never reaches the UI framework.

## 0.2.0-beta.35

- What the application shows does not change, and every stored file is read and written as before.
- The plugin contract exists: the crate `geppio-plugin-api` defines what a plugin declares in its manifest (`geppio-plugin.json`, version 1, API level 1.0), the closed vocabulary of capabilities with their tiers and scopes, what plugins share with one another, the messages between a plugin and the host with their error codes and budgets, and a declaration file for plugin authors, `sdk/geppio-plugin.d.ts`, generated from the crate. Nothing runs plugins yet.
- The contract reads a manifest or a plugin's message strictly before anything could act on it: one spelling per manifest, every refusal a typed problem at its place in the file and never a quotation of it; identity, chain and handle fields in a plugin's messages end that plugin, and nothing more is read from it; a plugin's name and purposes cannot hold controls, separators, direction overrides, format, invisible or private-use characters, the quotation marks GeppIO puts around a plugin's text, or more than three combining marks in a row, and a plugin's name never contains GeppIO or GeppLabs.
- Every value a plugin sends is measured as GeppIO writes it, which can be longer than the plugin wrote it; a provider's answer that is too large fails its caller's request instead of reaching it. The texts a plugin sends (its log, a failure's message) stay its data, shown only escaped; a failure of GeppIO's own reaches a plugin as a code, never as text. Storage keys hold no `"` or `\`, so the list of keys always fits one answer.
- The names of later capabilities are reserved, among them those of the engines GeppIO will offer to plugins (documents and the editor, the Explorer tree, Git, the terminal, search, the interface's panels and apps); official publisher names are reserved; a plugin's manifest can never claim a distribution level (refused at every level) or the internal class of plugins shipped with GeppIO.
- New texts, in English and pt-BR, for the consent and plugin screens to come: the names of the first six capabilities and of a shared feature, the sentence of each grant, the notice of a protected feature, the provenance of a plugin loaded from a folder and the quotation of a plugin's purpose. No screen shows them yet.
- The reading rules of stored files are stricter in their own code: a record is read only from a value that passed every check unchanged, a strict format cannot be read leniently by mistake, any JSON a record holds is read by the same checked pass, a number that is not finite is refused instead of written as `null`, and the description of a malformed file is cut and escaped so no text of the file reaches a diagnostic as it was.
- The repository checks hold the reading rules and the plugin contract to `no_std` outside their tests, refuse printing, build-time file reading, disk access and a build script in them, refuse the JSON library's value types in any record type (by any name or alias) and its renaming anywhere, check the contract's texts against both catalogs, and refuse a declaration file that differs from what the contract renders.
- The checks no longer pack and save a cache that was restored unchanged, which took about two minutes of every delivery's wait.

## 0.2.0-beta.34

- What the application shows does not change, and every stored file the application writes is read and written as before.
- The rules every stored and exchanged file is read by (its size, unique keys, depth, kind and version, then exactly the fields of its version) live in a crate of their own, `geppio-format`, the one implementation the plugin contract will also read its manifests and messages with.
- The value a file is read into is built by the same pass over the text that checks it. The JSON library's private raw-value key is therefore an ordinary key in every build: a strict format refuses it as a field it does not know; the preferences ignore it at their top level and are set aside as unrecognised when it appears inside one of their values. Before, in the application's own build, an object whose first key was that one was read as the JSON text inside its string, whose repeated keys and nesting the checks never saw.
- The repository checks refuse any use of files, the network, processes, the environment, threads or the clock in the crate of the reading rules.
- The size the release job reports for the executable is recorded (23,796,224 bytes), and the rules for the executable's size and for the waiting time of the checks are written down: the executable stays as small as possible without costing function, speed or robustness, and a delivery should wait at most 15 minutes for its checks.

## 0.2.0-beta.33

- What the application shows does not change.
- The application's executable is 3.95 MB smaller: 23.8 MB instead of 27.7 MB (23,795,712 bytes instead of 27,749,888 in a local build). The release build now optimises the whole program when it links it, which drops code that is never called; no feature, asset or check was removed, and the code is optimised as much as before.
- A crash report's backtrace names the right functions and gives their source lines when `geppio.pdb` is beside the executable.
- A release build takes longer: on a 4-core machine about 8 minutes from scratch instead of 4.5, and about 5.5 minutes instead of 1.5 after a change to the workspace alone.
- The JSON library is updated to the release that fixes two advisories about a reserved key in untrusted input (a forged raw value and a stack overflow from deep nesting); the dependency policy check passes again.
- The checks report the size of the release executable on every run and warn, without failing, when it is larger than the recorded size by more than 64 KiB, with the recorded size, the new size and the difference. The recorded size changes on purpose: `cargo run --locked -p xtask -- release-binary --record <bytes>`.

## 0.2.0-beta.32

- In Edit, a widget can be moved and resized with the keyboard. Tab reaches the widget's grip (the move handle at its top-left corner), which stays visible while it holds the focus, and the widget shows a focus ring. The arrow keys move the widget 10 px, Shift with an arrow 50 px; Ctrl with an arrow makes it larger (Right, Down) or smaller (Left, Up) by 10 px, with Shift 50 px. A key held down is one change, taken back with one Undo; Escape while the key is held cancels it. In the Sidebar, Up and Down move the widget one place, showing where it will go until the key comes up. A key that changes nothing does nothing.
- Assistive technology names the grip "Move" and the widget's name, and reads the keys, or the widget's new position or size after a change, as its description.
- Moving, resizing, dragging from the catalog and dropping on empty slots with the pointer work as before; the Workbench now does all of them through GeppUI's Board component.
- GeppUI's Board component can bring widgets in from outside the board (a catalog tile), show a stack's insertion line and place a move there on release, scroll a list under what is held over it and a canvas under what was taken from it, draw its overlays in two layers, change a running drag's areas, and move and resize a focused widget by keyboard as one gesture per held key, ended by the key coming up or the focus leaving and cancelled by Escape. Its grip is the widget's only tab stop; its resize zones no longer take the focus.
- The example program that uses GeppUI moves and resizes its widgets from the grip with the arrows, Shift and Ctrl.

## 0.2.0-beta.31

- What the application shows does not change.
- The Board component, which draws a board of widgets and runs its drag, resize, guide and transfer gestures, is now a library of its own, `geppui-board-view`, built on GeppUI and the layout engine; GeppUI itself no longer contains it.
- A program using the Board component can draw each widget with its own content and frame, switch the frames' edit handles and gestures on and off with an edit mode, offer places inside an area where a widget can be dropped (an empty slot), and read what each completed gesture did (moved, resized, moved to another area, placed, cancelled or refused, with the widget's new position and size) to tell assistive technology. The board's frames, handles and guides have element ids derived from the board's id, so two boards in one window never share one.
- GeppUI's view tests can drag an element by its id.
- The example program that uses GeppUI switches its board's edit mode on and off and gives each completed gesture a sentence for assistive technology.

## 0.2.0-beta.30

- What the application shows does not change.
- GeppUI, the component library, has a tab strip: one tab stop whose arrows choose the previous or next tab (Home and End the first and last), with close buttons, Delete to close the active tab once per press, tabs that scroll sideways with the active one kept in view, and tabs moved by dragging (a line shows where the tab will land) or with Ctrl+Shift and an arrow. The active tab stays the same tab while tabs are added, closed or moved.
- GeppUI has a splitter: the handle between two panes, side by side or one above the other, that keeps its pane's size within its limits; the arrows move it a step (Shift a long step), Home and End to its limits, Enter or a double click back to its default size, and a drag follows the pointer also outside the window until the button comes up or the window is left.
- The example program that uses GeppUI shows a tab strip of documents above its list and tree, with a splitter between them.

## 0.2.0-beta.29

- What the application shows does not change.
- GeppUI, the component library, has a virtual list: it builds only the rows on screen and a few more, so a list of 100,000 rows scrolls with the work of a short one. Rows of one height, of heights the program gives, or measured as they appear; the arrows, Page keys, Home and End move the cursor, Shift extends the selection and Ctrl+Space toggles a row when several can be selected, Enter opens the cursor's row (Enter and Space act once per press, also when held), typing the start of a name moves to it, and the selection and the top row stay with their rows when rows arrive or leave.
- GeppUI has a tree over that list: Right unfolds a node or goes to its first child, Left folds it or goes to its parent, and unfolding one node costs only that node's rows, also among 100,000. Folding a node whose rows held the cursor moves the cursor to that node. Assistive technology hears each row's level, its folded or unfolded state and its position among its siblings, and the cursor's row as the focused one.
- The example program that uses GeppUI opens a second window with a list of 100,000 rows and a tree of 1,000 folders.

## 0.2.0-beta.28

- The first run of the checks on GitHub found a test that depended on timing (a background save could finish before the test asked for it); the test now accepts both orders, and the test job reports every failing test instead of stopping at the first.

## 0.2.0-beta.27

- The repository now lives on GitHub (`GeppLabs/GeppIO`): verified changes are pushed to its `main`, and the repository checks require that name and its ID in the working rules.
- Issues gain `area:` labels that say what an Issue is about (accessibility, plugins, security, performance, the component libraries, the Workbench, GeppIO Code, data, text, tooling), beside its `type:`.

## 0.2.0-beta.26

- What the application shows does not change.
- Buttons, menu items and section summaries of the component library, and the notification filters, a notification's "mark as read", a maximized widget's button and the composition tiles' pin, star and options buttons, now act on Enter or Space when the key goes down, through the keymap a program can rebind; before, they acted when the key came back up. One press acts once: holding the key does not repeat the action, also when the first press moved the focus to another button.
- The scrollbars of scroll areas, menus and dialogs can be used with the pointer: drag the thumb (it keeps following the pointer outside the window until the button comes up), press the track to scroll a page, or an arrow to scroll a step. Before, they only showed the position.
- GeppUI, the component library, has a pressable element that every button is built on, one shared scrollbar, a framed text input whose clear button assistive technology can find, and an empty state with an icon, a title, a sentence and an action.

## 0.2.0-beta.25

- The keys of text fields, the code editor and its find widget, selects, menus, dialogs, scroll areas and segmented controls work as before; GeppUI now sends each of them as a named command through a keymap that a program using GeppUI can extend, rebind or replace, and the application installs GeppUI's default keys.
- The Windows key no longer stands in for Ctrl in text fields and the code editor, nor for the other modifiers in menus, selects and segmented controls; the system keeps nearly all of those combinations for itself.
- In a read-only editor, Alt+Shift+Insert and Ctrl+Alt+Shift+Insert show the read-only notice, as Shift+Insert does; before, they did nothing.
- The example program that uses GeppUI switches among the light, the dark and a theme of its own, shows GeppUI's texts in Portuguese and selects a field's text with Ctrl+Shift+A instead of Ctrl+A.
- The automated application cases wait while the element they are about to click is disabled, as a person would; a click that came a moment too early used to do nothing and fail the case later.

## 0.2.0-beta.24

- What the application shows and how it behaves do not change.
- GeppUI, the component library, can serve other programs: it keeps any number of custom themes besides the built-in light and dark ones (choosing one never loses another), takes its interface and fixed-width font families from the host, draws with its defaults when the host has not set it up, and shows only texts the host gives it, in English by default. Two editors or two boards in one window no longer share an element id.
- The focus handles of controls are kept per window and forgotten once a control is gone (a closed menu, a removed row), instead of accumulating for the whole session.
- The frozen motion clock (`GEPPIO_TEST_FREEZE`) and the trace's lines for the hover of the Settings button and the app switcher's indicator now exist only in the test build (`--features automation`).

## 0.2.0-beta.23

- Zoom scales the whole interface from 50% to 300% in steps of 10%. Ctrl+= now zooms in, as Ctrl+Plus does; Ctrl+- zooms out and Ctrl+0 returns to 100%, also while the terminal has the focus. The preferences keep the scale as a percentage; a zoom chosen in an earlier build starts again at 100%.
- Ctrl+W closes the current tab of the focused editor group and asks first about unsaved changes, as the tab's close button does; with no tab open it does nothing. The window no longer closes with Ctrl+W, only with its close button and Alt+F4.
- The terminal's shell gets the application's environment as it is, except the test variables (`GEPPIO_TEST_*`); its PowerShell module path is no longer replaced.
- The status bar's column counts characters, one per step of the caret with the arrow keys, so a character such as 😀 counts once. Search results count their columns the same way, and so do the length limits of text fields, of the search and replacement texts, of names and of project reports, and the terminal's input limit. The cursor tooltip and the search messages no longer mention UTF-16.
- Project search results arrive as the scan finds them, in batches of 100, instead of being asked for every 80 ms; the results and their order are the same. A search, a Quick Open list and a replacement preview are limited by what they hold (1,000 matches, the project's 4,096 entries, 100 files) instead of an estimate of their size in bytes, and the preview's limit message no longer mentions 128 KiB of metadata.

## 0.2.0-beta.22

- Creating or renaming a file or folder in the Explorer, and choosing a name in Save As, now refuse the few names Windows reserves that they still allowed: `COM0` and `LPT0` (with or without an extension) and `CONIN$` spelled with a dotless ı. The refusal shows the message they already show for a name that cannot be used.
- Files and folders that already exist with such names are still listed and still open as before, and creating or renaming inside a folder with such a name works. Inside a folder named like `conin$` or `con .txt`, which the Explorer already showed and opened, creating and renaming now work too.
- The data folder may now sit inside a folder with such a name (`com0`, `conin$`, `con .txt`); before, the application ran without saving there.
- Exporting a composition to a file name the application may not create (`COM0.geppio-layout.json`, `conin$.geppio-layout.json`, `con .geppio-layout.json`) is refused before anything is created, with the message shown when the destination cannot be written. Names the export already refused keep their message.
- A composition or layout file whose name Windows would take for a device outside its full path form (`con .geppio-layout.json`) is now read as the ordinary file it is.
- Nothing new can be named `.gıt` (with a dotless ı), a look-alike of `.git`; an existing `.gıt`, which Windows keeps apart from `.git`, is still listed and opened.
- A layout file larger than its 64 KiB limit is no longer read at all: the layout opens in recovery as before, the file stays on disk, and saving a preview replaces it (before, a file above 512 KiB could not be replaced from the application).
- Draft copies and project reports keep the names and ids they always accepted. The rules for names, paths and file sizes now live in one place, shared by every part of the application.

## 0.2.0-beta.21

- Every file the application keeps is written on one background thread. Changing a preference, choosing a bar, or showing, hiding or resizing a region no longer waits for the disk: if that write fails, its message comes a moment later ("Preferência alterada somente nesta sessão." for a preference, the layout's save or conflict message for the layout), after the change was shown as saved.
- Saving the layout when you ask for it (Salvar, Salvar e concluir, the compositions, the bar form, archiving, restoring, moving or deleting a bar) still waits for the write, up to 1 second: a conflict or a failure shows its message and Edit stays open with your changes. A save not finished within that second is reported as not saved.
- A layout changed by another program is never written over; after a save in the background fails, the application keeps the layout you saved until it is opened again.
- A preferences file that cannot be read (in use by another program, for example) is left as it is instead of being set aside; only a file the application does not recognize, or one too large, is set aside before the new one is written.
- Closing the window or quitting waits up to 2 seconds for the files still being written. A crash report says whether the writes waiting at that moment were finished first.
- A file the application writes moments after a file of the same name was deleted (by another program, for example) is no longer reported as not saved: Windows gives the new file the deleted one's creation time, and the check after the write now recognises the file without it.
- The window counts a copy of unsaved drafts waiting to be made as work in progress, so the automated tests wait for it; when a test's frame does not come, the report says what the window did meanwhile.

## 0.2.0-beta.20

- Nothing changes on screen.
- Every file the application keeps in its data folder is checked in one place: the folder, the file's name, its size limit and its identity. A link, junction or hard link where a stored file or the data folder belongs is refused, never followed.
- The layout, the preferences, the remembered project and the crash reports are written the same safe way as the copies of unsaved drafts: staged beside the file, flushed, renamed over it and read back, so a crash leaves the old or the new file, never part of one. A layout file changed by another program since it was read is no longer written over.
- Starting the application and keeping its own files never opens or inspects `%APPDATA%\geppio` or `%APPDATA%\geppio-native`. If the `GeppLabs` or `GeppIO` folder of the data folder is a link or junction, the application runs without saving, as it already did for the data folder itself.

## 0.2.0-beta.19

- The Portuguese interface reads more naturally: real plurals instead of "(s)", region names with their article ("Colocar na barra lateral"), and the glossary's terms ("Não versionado", "Excluído", "Cópias locais", "Catálogo de widgets", "aplicativo").

## 0.2.0-beta.18

- A Git pre-commit hook refuses a commit with whitespace errors or a finding of the secret scanner (`git config core.hooksPath scripts/hooks`).
- Issues that need meticulous work are marked critical (label `attention:critical`).
- The stored formats and the plugin API become a stable contract from the first published beta.

## 0.2.0-beta.17

- Nothing changes on screen.
- The application's files have their first stable formats, documented in `docs/architecture/data.md`: the layout (`workbench.json`), the preferences (`preferences.json`), the remembered project (`workspace-session.json`), the copies of unsaved drafts (`draft-recovery`), composition files (`.geppio-layout.json`) and project reports (`.geppio/tools.json`). Each file states its kind and version, is read strictly within its limits, and a file the application cannot read is kept untouched.
- Files written by earlier local builds are not read and are kept: the layout and the preferences open with their defaults, and the remembered project and draft copies, which have new file names, start empty.
- Project reports name each block's kind in `type`, and a file starts with `"kind": "geppio-project-reports", "version": 1`. A composition file names its widgets by their type ids (`"type": "host:file-editor"`).
- The Explorer and Quick Open order names the same way on every machine: case-insensitive first, then by the names themselves, comparing characters by code point. A few names may move: those with a capital whose lowercase form is two characters (such as `İ`), a final `Σ`, or characters beyond U+FFFF (such as emoji), which now sort after the other characters.

## 0.2.0-beta.16

- `scripts/precommit.sh` checks the staged change (whitespace and a secret scan) and stops on a finding.

## 0.2.0-beta.15

- Nothing changes in the application.
- The model's recorded results can now be regenerated from the model and reviewed as a diff: each area's cases (`src/geppio-core/tests/cases/`) are kept apart from what the model produces for them (`src/geppio-core/tests/golden/`), and `cargo run --locked -p xtask -- bless` rewrites the golden files. `cargo run --locked -p xtask -- check` now also checks that every case has its recorded result and that both files keep their layout.
- New tests check what must hold for any input, over the recorded cases and generated ones: widgets keep their gap, stay inside their region and within their sizes, a settled layout reflows to itself, undo then redo returns to the same state, a transfer keeps every widget, and a stored document survives being written and read. One known difference is listed in the tests: a layout that keeps the default Sidebar and Bottom panel sizes writes their size and visibility in the other order once it is read again; the values do not change.

## 0.2.0-beta.14

- Nothing changes on screen; a fresh profile starts as before.
- The demonstration widgets and their command-line flag, `--geppio-demo-fixtures`, are gone from the product. Tests and the test-only build use sample widgets instead, turned on there with `GEPPIO_TEST_SAMPLES=1`.
- The application no longer carries readers for superseded layout data: the workbench document has one version (`schemaVersion` 1), region sizes and visibility left in `preferences.json` by earlier versions are ignored, and the older freeform layout file is no longer imported. A layout saved by an earlier beta opens in recovery and is kept untouched.
- At most 14 custom bars besides Home are active in any layout.
- Plugin, widget and project report ids may be `constructor`.

## 0.2.0-beta.13

- Nothing changes on screen.
- A process the application starts inherits nothing it was not given: Git receives only its own input and output, the terminal's shell nothing at all.
- The operating-system code now lives in its own crate, `geppio-platform`, the only one allowed to contain `unsafe` code; the repository checks refuse it anywhere else.

## 0.2.0-beta.12

- The interface uses one name for each part of the product. In Portuguese, the narrow strip of buttons is "Barra de botões" (it was "barrinha"); the three regions are always "Área principal", "Barra lateral" and "Painel inferior", also in the widget catalog, the composition forms and the splitters (they were also "Principal", "Lateral", "Inferior", "Barra inferior", "Sidebar", "Main" and "Bottom"); and the strip of information at the bottom is "Barra de status" (it was "Barra de estado").
- The English wording was made consistent: the same terms throughout ("Main area", "Sidebar", "Bottom panel", "slot", "minimum sizes", "apps", "local copies"), sentence case, one ellipsis character, and the edit-mode hint names the buttons as they are labelled ("Save edits", "Finish").

## 0.2.0-beta.11

- The repository checks refuse a tracked file that contains the name of the account running them.

## 0.2.0-beta.10

- The whole interface is now available in English and in Portuguese: GeppIO Code (Explorer, editor tabs and groups, project search and replacement, Quick Open, Git, the terminal, local copies, project reports, the project menu) and every dialog, notice and accessibility name follow the chosen language.
- The editor's find widget and its read-only notice are in Portuguese when the interface is.
- A count of one reads in the singular ("1 arquivo", "1 widget", "1 aba").
- Dates follow the interface language: `29/11/2026, 21:15:21` in Portuguese and `2026-11-29 21:15:21` in English. The required-field message follows the interface language instead of the system's.
- Messages that named a region by an internal word now use its name: "Área principal", "Barra lateral", "Painel inferior" (in English "Main area", "Sidebar", "Bottom panel").
- Stored data holds ids instead of display text: the remembered project stores each tab's language as `plain-text`, `json`, `typescript`, `javascript`, `markdown`, `css` or `html`, and a bar the user did not name stores `bars.default_tools`. A remembered project saved with the old language names is not read.
- `cargo run --locked -p xtask -- check i18n` also refuses a catalog id that no code names, a lookup of a text by its Portuguese sentence, and a string literal with a non-ASCII letter outside `xtask/i18n-allowlist.txt`.

## 0.2.0-beta.9

- The interface texts now live in two catalogs, English and pt-BR, under English message ids; a missing id no longer builds. English was added for 24 sentences that had none, so they no longer appear in Portuguese in the English interface. Nothing else changes on screen.
- The repository checks the catalogs with `cargo run --locked -p xtask -- check i18n`: canonical form, the same ids in both, every id used.

## 0.2.0-beta.8

- More screens are covered by recorded baselines: the title bar's menus, every page of Settings, custom bars, the composition library, docked and floating widgets, pairs and swaps, a maximized widget, editor tabs and groups, Quick Open, the project search and replacement, Git with a repository, the terminal, draft recovery after a restart, the project reports and the floating windows. The main screens are also recorded in English.
- The test-only build's click can hold Ctrl, Shift or Alt, and the replacement hold hook (`GEPPIO_TEST_REPLACE_HOLD`) is documented.

## 0.2.0-beta.7

- The Plugins panel now shows that plugins arrive in a future version. The placeholder plugin manager is gone, with its developer mode, local folder loading and signed package picker, and so are the plugin filters of the widget catalog and the bar editor and the plugin templates of the composition library.
- The application no longer reads or writes a plugin inventory.

## 0.2.0-beta.6

- Every interactive element of the application has a stable automation id and, where its text names it, an accessible role and name; text fields, code editors and their find widgets get an id per instance.
- A test-only build of the application (`target/uitest/`) can be driven by element id over its standard input and output, and `geppio-uitest` runs application cases against it and compares their semantic snapshots with recorded baselines. The release build is checked to contain none of it.

## 0.2.0-beta.5

- GeppUI's controls expose their id to assistive technology as a stable automation id.
- GeppUI components and the Workbench have view tests: real screens in a test window, with no OS window and no GPU, driven by those ids.

## 0.2.0-beta.4

- When the application hits an unexpected error it now says so and saves a report (version, time, error and location, no file contents) in the `diagnostics` folder of its data folder, keeping the ten most recent. If the main window cannot be opened, it explains instead of closing silently.

## 0.2.0-beta.3

- Continuous integration: lint and policy, tests, and the release build run as parallel jobs, with a dependency cache that a version change does not invalidate, plus a secret scan of the history.

## 0.2.0-beta.2

- The repository checks its own rules with `cargo run --locked -p xtask -- check`: crate directions, where `unsafe` and FFI may appear, dependency pins and sources, the version and this changelog, Markdown links and file sizes.

## 0.2.0-beta.1

- First beta of the GeppIO desktop workbench as a Rust workspace: the GeppUI component library, the GeppUI Board layout engine, the product model and the application.
- The application keeps its data in its own folder, `%APPDATA%\GeppLabs\GeppIO`, and starts with an empty profile.
- Stored formats are versioned from this release on.
