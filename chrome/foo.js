chrome.action.onClicked.addListener(() =>
	chrome.runtime.sendNativeMessage(
		'io.github.crosspet',
		{ text: 'Hello Native' },
		console.log,
	)
);
