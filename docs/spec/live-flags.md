# Live Account Feature Flags (`1.3.14.3042`)

Resolved remote-config property values read via `platform.getRemoteConfiguration().getValue(name)` on the isolated official Spotify desktop client (`1.3.14.3042`). Covers every feature flag named across the shell, content, and player specifications and their verification checklists.

- Source: live `RemoteConfiguration` instance in running client (`1.3.14.3042`), compared against client defaults in the loaded property schema (`52016`, `43395`, and page modules).
- Contains flag names, code defaults, and live values only; no account data.

## Shell & Core UI Flags (51 flags)

| Flag | Module | Code default | Live value | Differs? | Specs |
| --- | --- | --- | --- | --- | --- |
| `clearStreamSlotOnSponsoredContextMismatch` | `52016` | `false` | `false` | no | `now-playing-bar` |
| `enableAudiobookCardPlayButton` | `52016` | `false` | `true` | **yes** | `library-sidebar` |
| `enableConnectedStateObserver` | `52016` | `true` | `true` | no | `now-playing-bar` |
| `enableContentExperiencePlayerControls` | `52016` | `false` | `true` | **yes** | `now-playing-bar` |
| `enableContextMenuLayoutV2` | `52016` | `false` | `true` | **yes** | `context-menus`, checklist |
| `enableCurationTraitForAllEntities` | `52016` | `false` | `true` | **yes** | `playlist-page`, `context-menus` |
| `enableExcludeTrackFromTasteProfile` | `52016` | `false` | `true` | **yes** | `context-menus` |
| `enableFolderPlayback` | `52016` | `true` | `true` | no | `library-sidebar`, `context-menus` |
| `enableFullscreenLibrary` | `52016` | `false` | `true` | **yes** | `global-shell`, `library-sidebar`, checklist |
| `enableLyricsFullAvailabilityCheck` | `52016` | `false` | `false` | no | `now-playing-bar` |
| `enableNPBNext` | `52016` | `false` | `false` | no | `tokens`, `global-shell`, `now-playing-bar`, checklist |
| `enableNavbarUpdateFlow` | `52016` | `"Control"` | `"Control"` | no | `context-menus` |
| `enableNotificationCenter` | `52016` | `false` | `true` | **yes** | `context-menus` |
| `enableNowPlayingBarConnectPopup` | `52016` | `false` | `false` | no | `now-playing-bar`, checklist |
| `enableNowPlayingBarConnectStateInline` | `52016` | `false` | `false` | no | `now-playing-bar`, checklist |
| `enableNowPlayingBarVideo` | `43395` | `false` | `true` | **yes** | `now-playing-bar` |
| `enableNowPlayingViewCinema` | `52016` | `false` | `false` | no | `now-playing-bar`, checklist |
| `enablePanelCoordinationSidebarNoGrow` | `52016` | `false` | `false` | no | `global-shell` |
| `enablePanelDefaultWidthFixed` | `52016` | `false` | `false` | no | `global-shell`, checklist |
| `enablePiPMiniPlayer` | `52016` | `true` | `true` | no | `global-shell` |
| `enablePiPMiniPlayerAutoOpenOnDesktop` | `52016` | `"off"` | `"off"` | no | `global-shell` |
| `enablePlaylistSessionControlChips` | `52016` | `false` | `true` | **yes** | `playlist-page` |
| `enablePlaylistToolbarOnSpotifySets` | `52016` | `false` | `false` | no | `playlist-page` |
| `enablePlaylistToolbarOnUserPlaylists` | `52016` | `false` | `false` | no | `playlist-page` |
| `enablePlaylistTraits` | `52016` | `false` | `false` | no | `playlist-page`, checklist |
| `enableReportAlbum` | `52016` | `false` | `false` | no | `context-menus` |
| `enableReportAudiobookAuthors` | `52016` | `false` | `true` | **yes** | `context-menus` |
| `enableReportMusicVideo` | `52016` | `false` | `false` | no | `context-menus` |
| `enableReportPodcastEpisodes` | `52016` | `false` | `false` | no | `context-menus` |
| `enableReportPodcastShows` | `52016` | `false` | `false` | no | `context-menus` |
| `enableReportTrack` | `52016` | `false` | `false` | no | `context-menus` |
| `enableShareActionBarButton` | `52016` | `false` | `false` | no | `playlist-page` |
| `enableShareDialog` | `52016` | `"Control"` | `"Control"` | no | `playlist-page`, `context-menus`, checklist |
| `enableSkipNextTooltip` | `52016` | `"disabled"` | `"compact"` | **yes** | `now-playing-bar`, checklist |
| `enableSleepTimer` | `52016` | `false` | `true` | **yes** | `context-menus`, `now-playing-bar`, checklist |
| `enableSnake` | `52016` | `false` | `false` | no | `context-menus` |
| `enableSocialPrompting` | `52016` | `false` | `false` | no | `playlist-page` |
| `enableStrangerThingsEasterEgg` | `52016` | `false` | `false` | no | `now-playing-bar` |
| `enableTracklistColumnsV2` | `52016` | `false` | `false` | no | `track-row`, checklist |
| `enableVideoThumbnailScrubbing` | `43395` | `false` | `true` | **yes** | `now-playing-bar` |
| `enableWrapped2025ListenCount` | `52016` | `false` | `false` | no | `track-row` |
| `enableWrapped2026ListenCount` | `52016` | `false` | `false` | no | `track-row` |
| `enableYLXAddEventsCTA` | `52016` | `false` | `false` | no | `library-sidebar` |
| `enableYLXPrereleaseAlbums` | `52016` | `false` | `true` | **yes** | `library-sidebar` |
| `enableYLXTypeaheadSearch` | `52016` | `false` | `false` | no | `library-sidebar`, checklist |
| `enableYlxCustomFilterOrder` | `52016` | `false` | `false` | no | `library-sidebar` |
| `enableYlxExtendedFilters` | `52016` | `false` | `false` | no | `library-sidebar` |
| `enableYlxMultiSelect` | `52016` | `false` | `false` | no | `library-sidebar`, checklist |
| `enableYourAllTimeTopSongsStreamCounts` | `52016` | `false` | `true` | **yes** | `track-row` |
| `enableYourLibraryTagFilters` | `52016` | `false` | `false` | no | `library-sidebar` |
| `ylxMaxSelectedFilters` | `52016` | `2` | `2` | no | `library-sidebar` |

## Notable Live Branches Affecting Verification

- `enableFullscreenLibrary = true`: disables the left-sidebar `EXPANDED` (`584px+`) drag/button state (`canExpand = false`) and renders the Fullscreen Library toggle instead.
- `enableContextMenuLayoutV2 = true`: context menus render using the Context Menu 2.0 layout.
- `enableExcludeTrackFromTasteProfile = true` and `enableSleepTimer = true`: appear in eligible track context menus (and Sleep Timer in Talk/Podcast player bar).
- `enableNotificationCenter = true`: adds a divider after Log out and a trailing Notification Center item in the User Widget menu.
- `enableSkipNextTooltip = "compact"`: Next button shows a next-item preview tooltip when a next track is queued/available.
- `enableNPBNext = false`, `enableNowPlayingViewCinema = false`, `enableNowPlayingBarConnectPopup = false`, `enableNowPlayingBarConnectStateInline = false`: Now Playing Bar uses the standard `72px` layout with `56×56px` cover and panel-mode Device Picker.
- `enablePlaylistTraits = false`, `enablePlaylistToolbarOnUserPlaylists = false`, `enablePlaylistToolbarOnSpotifySets = false`, `enableTracklistColumnsV2 = false`, `enableYlxMultiSelect = false`, `enableYLXTypeaheadSearch = false`, `enableShareDialog = "Control"`: standard playlist page, standard tracklist columns, Share submenu (not unified dialog).

## Content & Player Page Flags (95 flags)

| Flag | Code default | Live value | Differs? | Specs |
| --- | --- | --- | --- | --- |
| `homeSectionsLimits` | `10` | `10` | no | `home` |
| `homeFullPageSectionsLimits` | `20` | `20` | no | `home` |
| `shortcutsGridMinSize` | `700` | `700` | no | `home` |
| `enableHomeFollowingSubfeeds` | `false` | `true` | **yes** | `home` |
| `enableHomeChipsHighlight` | `false` | `false` | no | `home` |
| `enableHomePin` | `false` | `false` | no | `home` |
| `enableNewRecentsPage` | `false` | `true` | **yes** | `home` |
| `enableYourDJ` | `false` | `false` | no | `home` |
| `enableWatchFeed` | `false` | `true` | **yes** | `home` |
| `enableHybridHomeLowDensity` | `false` | `false` | no | `home` |
| `enableHomePodcastVideosCarousel` | `false` | `false` | no | `home` |
| `enableHomeChapterVideoCards` | `false` | `false` | no | `home` |
| `enablePreviewPlayerPool` | `false` | `false` | no | `home` |
| `enableFeedBaselineAudioPreviews` | `false` | `true` | **yes** | `home` |
| `enableFeedBaselineVideoPreviews` | `false` | `true` | **yes** | `home` |
| `enableFeedBaselineTranscripts` | `false` | `true` | **yes** | `home` |
| `enable1DCardPreviewReporting` | `false` | `true` | **yes** | `home` |
| `enableSearchSuggestions` | `false` | `true` | **yes** | `search` |
| `enableRecentSearchesDropDownTraits` | `false` | `false` | no | `search` |
| `enableSearchResultsAsList` | `"DISABLED"` | `"LIST_WITH_TOP_RESULT"` | **yes** | `search` |
| `enableVideoSearch` | `false` | `false` | no | `search` |
| `enableAuthorPage` | `false` | `true` | **yes** | `search` |
| `enableSearchToPrompt` | `false` | `false` | no | `search` |
| `enableAlbumPrereleaseAsNativeAlbumEntryPointsSearch` | `false` | `false` | no | `search` |
| `enableRelatedVideos` | `false` | `true` | **yes** | `search`, `artist`, `now-playing-view`, `profile` |
| `enableImprovedCinemaModeOpenOnMusicVideoPlayback` | `false` | `true` | **yes** | `search`, `now-playing-view`, `settings` |
| `enableAlbumTraits` | `false` | `false` | no | `album` |
| `enablePrereleaseEntityHeaderNew` | `false` | `false` | no | `album` |
| `enableAlbumPrereleaseAsNativeAlbumPreSaveUri` | `"prerelease_uri"` | `"album_uri"` | **yes** | `album` |
| `enableAlbumPrereleaseAsNativeAlbumShareUrl` | `"prerelease_uri"` | `"album_uri"` | **yes** | `album` |
| `enableFreshFindsForward` | `false` | `true` | **yes** | `artist` |
| `enableArtistHeaderImageModal` | `false` | `false` | no | `artist` |
| `enableAdaptiveTitleEntities` | `false` | `true` | **yes** | `artist` |
| `enableUnmappedVideos` | `false` | `false` | no | `artist` |
| `enableAlbumPrereleaseAsNativeAlbumEntryPoints` | `false` | `true` | **yes** | `artist` |
| `enableMusicVideoThumbnailsSeoHoldbackDwp` | `false` | `false` | no | `artist` |
| `enableRegisteredArtistBanner` | `false` | `true` | **yes** | `artist` |
| `enableReportArtistAbout` | `false` | `true` | **yes** | `artist` |
| `enableShowTraits` | `false` | `false` | no | `show-and-episode` |
| `enableShowEpisodeListHeaderFilter` | `false` | `true` | **yes** | `show-and-episode` |
| `enableAudiobookCopyrightsOverride` | `false` | `false` | no | `show-and-episode` |
| `enableEpisodeCoverArtModal` | `false` | `true` | **yes** | `show-and-episode` |
| `episodeTranscriptTabSource` | `"CDN"` | `"READ_ALONG"` | **yes** | `show-and-episode` |
| `episodeTranscriptAdditionalSections` | `false` | `false` | no | `show-and-episode` |
| `enablePodcastDescriptionAutomaticLinkification` | `false` | `false` | no | `show-and-episode` |
| `enableLibraryUserCustomizationDistribution` | `false` | `false` | no | `show-and-episode` |
| `enableContextMenuShortcuts` | `false` | `true` | **yes** | `keyboard-shortcuts`, `settings` |
| `enableDebugTools` | `false` | `false` | no | `keyboard-shortcuts` |
| `enableFullscreenMode` | `false` | `true` | **yes** | `now-playing-view` |
| `enableNpvCreditsImpressions` | `false` | `true` | **yes** | `now-playing-view` |
| `enableAiDisclosure` | `false` | `false` | no | `now-playing-view` |
| `enableAiCreditsAttribution` | `false` | `true` | **yes** | `now-playing-view` |
| `enableAiPersonaBadge` | `true` | `true` | no | `now-playing-view` |
| `embeddedAdsRefreshTimeInterval` | `1800` | `1800` | no | `now-playing-view` |
| `enableEmbeddedAdsCarousel` | `false` | `false` | no | `now-playing-view` |
| `enableEmbeddedAdHtmlDisplay` | `false` | `false` | no | `now-playing-view` |
| `enableEmbeddedAdHtmlVideoMonitoring` | `false` | `false` | no | `now-playing-view` |
| `enableEmbeddedNpvVisibleImpression` | `false` | `false` | no | `now-playing-view` |
| `enable_ad_feedback_milestone_1` | `false` | `true` | **yes** | `now-playing-view` |
| `enable_ad_feedback_embedded_npv_display` | `true` | `true` | no | `now-playing-view` |
| `enable_ad_feedback_embedded_npv_carousel` | `true` | `true` | no | `now-playing-view` |
| `enableQueueTraitsListRow` | `false` | `false` | no | `queue` |
| `listenAlongExperience` | `"off"` | `"off"` | no | `queue`, `settings` |
| `enableLyrics` | `true` | `true` | no | `lyrics` |
| `enableLyricsTranslations` | `"CONTROL"` | `"CONTROL"` | no | `lyrics` |
| `enableSingAlong` | `false` | `false` | no | `lyrics` |
| `enableLyricsUpsell` | `false` | `false` | no | `lyrics` |
| `forceLyricsUpsell` | `"CONTROL"` | `"CONTROL"` | no | `lyrics` |
| `enableLyricsSnippetViewEvent` | `false` | `false` | no | `lyrics` |
| `enableUserTopTracks` | `true` | `false` | **yes** | `profile` |
| `enableEntityHeaderNew` | `false` | `false` | no | `profile` |
| `enableHideListeningActivityFromProfile` | `false` | `true` | **yes** | `profile` |
| `enableAccountIdProfileUrls` | `false` | `false` | no | `profile` |
| `enableAccountIdUrlRedirect` | `false` | `false` | no | `profile` |
| `enableDesktopSettingsReorganization` | `false` | `true` | **yes** | `settings` |
| `enableAgeAssuranceSettings` | `false` | `false` | no | `settings` |
| `enableAgeAssuranceLocalFlow` | `true` | `true` | no | `settings` |
| `enableParentalControlsSettings` | `false` | `false` | no | `settings` |
| `enableDSASetting` | `false` | `false` | no | `settings` |
| `enableExclusiveModeSetting` | `false` | `true` | **yes** | `settings` |
| `enableExclusiveModeSettingOnMac` | `false` | `false` | no | `settings` |
| `enableForceVolumeInExclusiveMode` | `false` | `true` | **yes** | `settings` |
| `enableEqualizer` | `false` | `true` | **yes** | `settings` |
| `enable_controlling_remote_device_equalizer` | `false` | `true` | **yes** | `settings` |
| `enable_controlling_remote_device_normalization` | `false` | `true` | **yes** | `settings` |
| `enableOtfn` | `false` | `false` | no | `settings` |
| `enableTrackChangeNotificationsToggle` | `false` | `true` | **yes** | `settings` |
| `showMusicVideoSettings` | `false` | `true` | **yes** | `settings` |
| `enableListPrivateByDefaultSetting` | `false` | `false` | no | `settings` |
| `crossfade_enabled` | `true` | `true` | no | `settings` |
| `automix_enabled` | `true` | `true` | no | `settings` |
| `enableShuffleSettings` | `false` | `true` | **yes** | `settings` |
| `enableCentralisedSmartShuffleToggle` | `false` | `true` | **yes** | `settings` |
| `enableLauncherAutoStartToggleWindowsStore` | `true` | `true` | no | `settings` |
| `enableLauncherAutoStartToggleWindowsNonStore` | `false` | `false` | no | `settings` |
| `enableLauncherAutoStartToggleMacOS` | `false` | `false` | no | `settings` |

## Additional Live Branches Affecting Content & Player Verification

- `enableSearchSuggestions = true` and `enableSearchResultsAsList = "LIST_WITH_TOP_RESULT"`: global search opens the live suggestions dropdown and `/search/:query` renders Unified List mode with Hero Top Result (`enableVideoSearch = false`, `enableRecentSearchesDropDownTraits = false`).
- `enableHomeFollowingSubfeeds = true`, `enableNewRecentsPage = true`, `enableWatchFeed = true`: Home Following subfeeds, new Recently Played shelf, and Watch Feed are enabled (`enableHomeChipsHighlight = false`, `enableHomePin = false`, `enableHybridHomeLowDensity = false`, `enableYourDJ = false`).
- `enableDesktopSettingsReorganization = true`: Settings uses the V2 layout (dividers, subtitles, Audio Output, Volume Controls, Track Transitions) with `enableEqualizer = true`, `enableExclusiveModeSetting = true`, `enableForceVolumeInExclusiveMode = true`, `enableShuffleSettings = true`, `enableCentralisedSmartShuffleToggle = true`.
- `enableUserTopTracks = false`: overrides code default `true` on this account (affects Own Profile Top Tracks shelf).
- `enableLyrics = true`, `enableLyricsTranslations = "CONTROL"`, `enableSingAlong = false`, `enableLyricsUpsell = false`: standard synced lyrics active; translations and Sing-Along inactive.
- `episodeTranscriptTabSource = "READ_ALONG"`, `enableEpisodeCoverArtModal = true`, `enableShowEpisodeListHeaderFilter = true`: Read-Along transcript source and episode cover modal are active (`enableShowTraits = false`, `enableAlbumTraits = false`).

## Social pass on Windows 1.3.14.3042

Read through RemoteConfiguration.getValue. Seven earlier flags matched.

| Flag | Code default | Live |
| --- | --- | --- |
| `listenAlongExperience` | `"off"` | `"off"` |
| `enableJamResolveForDevicePicker` | `false` | `true` |
| `enableBLEJamBroadcasting` | `false` | `false` |
| `enablePiPMiniPlayerJamQR` | `false` | `false` |
| `hideCastInfo` | `false` | `false` |
| `enableUnsupportedDeviceHelp` | `false` | `false` |
| `messageBoxMinDaysAfterDismissed` | `30` | `30` |
| `enableNewListeningActivity` | `"control"` | `"control"` |
| `enableAgeAssuranceFriendActivity` | `false` | `false` |
| `enableHideListeningActivityFromProfile` | `false` | `true` |
| `enableHomeFollowingSubfeeds` | `false` | `true` |
| `enableTrackChangeNotificationsToggle` | `false` | `true` |
| `enableRewriteImageSrcForPlatform` | `false` | `false` |
| `enableGenericImageComponentSrcOptimization` | `false` | `false` |
| `image2OptimizerAllowlistedCollectionIdsBitmask` | `255` | `255` |
