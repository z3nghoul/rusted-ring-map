Rusted Ring Map
===============

An offline Elden Ring map that marks what you have already found.

You need Windows 10 or 11, your own copy of Elden Ring on this PC and about 1.2 GB of free space.

How to start
------------
Unpack the whole archive into a normal folder. Do not run the program from inside the zip.

Run rusted-ring-map.exe. The first time it looks for the game through Steam. If it cannot find it,
choose eldenring.exe yourself. It is usually in steamapps\common\ELDEN RING\Game.
If the game is not on this PC, press "Import a map" and choose a ready map archive (.zip).
Otherwise the program prepares the map from the game files. This usually takes under a minute and about
575 MB. If you close the window too early, it starts over next time.

The map is dark at first: as in the game, land stays covered until you pick up its map fragment,
and regions you have not visited are hidden as spoilers.
The bar at the top lets you link a character from your save, and what you have found is then marked by
itself. Or show everything without a save.

After an update of the game or of this program the bar offers to prepare the map again.
Your marks stay.

Is it safe
----------
The game and the saves are only read. The program does not attach to the running game. It goes online
only if you allow it to look for new versions: then it asks GitHub for the latest version number at
startup and sends nothing about you or your saves. How the anti-cheat reacts to reading the game files while the game is running was not
tested, so close the game before you prepare the map.

Windows may say that it protected your PC, because the build is not signed. Click "More info", then
"Run anyway".

Where things are and how to uninstall
-------------------------------------
The map, your marks, profiles and settings are in %LOCALAPPDATA%\rusted-ring-map.
To remove everything, close the program and delete that folder and the unpacked one.

This is a fan project. It is not affiliated with FromSoftware, Bandai Namco or the Rust Foundation.
Terms and the packages used: the licenses folder.
