// CC0 stand-in for tests, written in our own words: the hole Add-On other
// bot Add-Ons build on, whose spawn pad shape they borrow.
datablock fxDTSBrickData (BrickStandInHoleData)
{
	brickFile = "./8xSpawn.blb";
	category = "Special";
	subCategory = "Holes";
	uiName = "Empty Hole";
};

// The hole Add-On's wrench rows, in our own words: the handlers the port's
// host rules replace.

function AIPlayer::lookAtPlayer(%obj, %opt, %client)
{
	if (%obj.hEventLastLookTime + 600 > getSimTime())
		return;
	%obj.hEventLastLookTime = getSimTime();
	%obj.setAimLocation(%client.player.getEyePoint());
}

function AIPlayer::lookAtBrick(%obj, %target)
{
	%tBrick = hReturnNamedBrick(%obj.spawnBrick.getGroup(), getWord(%target, 0));
	if (isObject(%tBrick))
		%obj.setAimLocation(%tBrick.getPosition());
}

function AIPlayer::goToBrick(%obj, %target)
{
	%tBrick = hReturnNamedBrick(%obj.spawnBrick.getGroup(), getWord(%target, 0));
	if (isObject(%tBrick))
	{
		%obj.hPathBrick = %tBrick;
		%obj.hLoop();
	}
}

function AIPlayer::setRunSpeed(%obj, %speed)
{
	%obj.setMoveSpeed(%speed);
	%obj.hMaxMoveSpeed = %speed;
}

function AIPlayer::playGesture(%obj, %list)
{
	%gest = $holeBotGestures[%list];
	if (%gest $= "ArmUp")
	{
		%obj.hDefaultThread = "armReadyRight";
		%obj.playThread(1, "armReadyRight");
		return;
	}
	%obj.playThread(2, %gest);
}

function AIPlayer::setActivateDirection(%obj, %dir)
{
	%obj.hActivateDirection = %dir;
}

function fxDTSBrick::setBotType(%obj, %list)
{
	if (getSimTime() < %obj.hLastSpawnTime + 500)
		return;
	%obj.hBotType = %list;
}

function AIPlayer::SetIdleBehavior(%obj, %list)
{
	%search = $hBotIdleEvent[%list];
	if (%search $= "Off")
		%obj.hIdle = 0;
	else
		%obj.hIdle = 1;
}

function AIPlayer::dropItem(%obj, %dataBlock, %per)
{
	if (getRandom(1, 100) > %per)
		return;
	%item = new item()
	{
		datablock = %dataBlock;
	};
	%item.schedulePop();
}

function AIPlayer::setWeapon(%obj, %item)
{
	if (%item == -1)
	{
		%obj.unMountImage(0);
		%obj.playThread(1, %obj.hDefaultThread);
		return;
	}
	%obj.mountImage(%item, 0);
	%obj.playThread(1, %obj.hDefaultThread);
}

function AIPlayer::setTeam(%obj, %list, %custom)
{
	%aList[%a = 0] = "enemy";
	%aList[%a++] = "neutral";
	%aList[%a++] = "friendly";
	%aList[%a++] = "mercenary";
	%aList[%a++] = "owner";
	%aList[%a++] = "custom";
	if (%aList[%list] $= "custom")
		%obj.hType = %custom;
	else
		%obj.hType = %aList[%list];
}

function AIPlayer::setRandomAppearance(%obj, %style)
{
	%skinColor = getRandomBotSkinColor();
	%obj.headColor = %skinColor;
	%obj.lhandColor = %skinColor;
	%obj.rhandColor = %skinColor;
}

function AIPlayer::setAppearance(%obj, %list, %body, %colorA, %colorB)
{
	if (%list == 0)
	{
		// Blockhead
		%obj.llegColor = "0.2 0 0.8 1";
		%obj.chestColor = "1 1 1 1";
		%obj.faceName = "smiley";
	}
	if (%list == 1)
	{
		// Caveman
		%obj.llegColor = "1 0.878 0.611 1";
		%obj.chestColor = "1 0.878 0.611 1";
		%obj.faceName = "smileyRedBeard2";
	}
}
