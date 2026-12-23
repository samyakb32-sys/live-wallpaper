Start-App $mp4 @{ fit = "Fill" }
Shot "01-window"
Measure-App "window open"
Close-Window
Shot "02-fill"
Measure-App "tray"
powercfg /requests
Start-App $mp4 @{ fit = "Fit" } -Background
Shot "03-fit"
