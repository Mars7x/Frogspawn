// Skaera owns UIApplicationMain and the scene. Only the handoff to Horizon
// needs UIKit and Core Foundation, and it must leave the original touch event.
#import <UIKit/UIKit.h>
#import <stdatomic.h>
#import <Security/Security.h>
#import <time.h>

extern void horizon_ios_run(int argc, const char *const *argv) __attribute__((noreturn));

extern void horizon_ios_launch_observer(void (*report)(float), void (*frame)(int));

// The launcher remains visible above the game's normal-level window without
// taking key status back from it. The runtime notifies us on the main thread.
extern int horizon_ios_profile(const char *, const char *, const char *, int, void (*)(void));
extern void horizon_ios_resume(const char *);
static _Atomic(float) progress;
static UIWindow *home, *game;
static BOOL launching;
static BOOL queued;
extern int horizon_ios_cancel_launch(void);

int frogspawn_cancel_launch(void) {
    if (!launching) return 0;
    if (queued) {
        queued = NO;
        return 1;
    }
    return horizon_ios_cancel_launch();
}
// Count successful gameplay render intervals only. Pauses and time spent
// in the background must not contribute to the average.
static uint64_t lastFrame, intervals, elapsed;
static void measure(int playing) {
    if (!playing || UIApplication.sharedApplication.applicationState != UIApplicationStateActive) {
        lastFrame = 0;
        return;
    }
    uint64_t now = clock_gettime_nsec_np(CLOCK_MONOTONIC_RAW);
    if (lastFrame) {
        elapsed += now - lastFrame;
        ++intervals;
    }
    lastFrame = now;
}
static void (*returned)(int, int);
int frogspawn_running(void) { return game != nil; }
static void saved(void) {
    CFRunLoopPerformBlock(CFRunLoopGetMain(), kCFRunLoopDefaultMode, ^{
        if (!game) game = home.windowScene.keyWindow;
        launching = NO;
        atomic_store(&progress, 0);
        [home.layer removeAllAnimations];
        home.windowLevel = UIWindowLevelNormal;
        home.alpha = 1;
        home.userInteractionEnabled = YES;
        [home makeKeyAndVisible];
        game.hidden = YES;
        [home.rootViewController setNeedsUpdateOfSupportedInterfaceOrientations];
        UIWindowSceneGeometryPreferencesIOS *automatic =
            [[UIWindowSceneGeometryPreferencesIOS alloc] initWithInterfaceOrientations:UIInterfaceOrientationMaskAllButUpsideDown];
        [home.windowScene requestGeometryUpdateWithPreferences:automatic errorHandler:nil];
        int fps = elapsed >= 1000000000 ? (int)(intervals * 1e9 / elapsed + 0.5) : 0;
        returned(fps, (int)NSProcessInfo.processInfo.thermalState);
    });
    CFRunLoopWakeUp(CFRunLoopGetMain());
}

float frogspawn_load_progress(void) {
    float current = atomic_load(&progress);
    if (current < 0) atomic_store(&progress, 0);
    return current;
}

static void present_frame(float fraction) {
    if (fraction > atomic_load(&progress)) atomic_store(&progress, fraction);
    if (fraction < 1 || !launching) return;
    UIWindow *launcher = home;
    launcher.userInteractionEnabled = NO;
    UIWindow *active = launcher.windowScene.keyWindow;
    if (active && active != launcher) game = active;
    [UIView animateWithDuration:UIAccessibilityIsReduceMotionEnabled() ? 0 : 0.18
                     animations:^{ launcher.alpha = 0; }
                     completion:^(BOOL finished) { if (finished && launching) launcher.hidden = YES; }];
}

const char *frogspawn_documents(void) {
    static NSString *documents;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        documents = [NSFileManager.defaultManager URLsForDirectory:NSDocumentDirectory
            inDomains:NSUserDomainMask].firstObject.path;
    });
    return documents.UTF8String;
}

int frogspawn_launch(int argc, const char *const *argv, const char *folder,
                     const char *session, const char *skin, const char *cape, int slim,
                     void (*done)(int, int)) {
    UIApplication *app = UIApplication.sharedApplication;
    if (launching || app.applicationState != UIApplicationStateActive) return 0;
    UIWindow *launcher = nil;
    for (UIScene *scene in app.connectedScenes) {
        if (scene.activationState == UISceneActivationStateForegroundActive &&
            [scene isKindOfClass:UIWindowScene.class]) {
            launcher = ((UIWindowScene *)scene).keyWindow;
            if (launcher) break;
        }
    }
    if (!launcher) return 0;
    atomic_store(&progress, 0);
    NSMutableArray<NSString *> *arguments = [NSMutableArray arrayWithCapacity:argc];
    for (int i = 0; i < argc; ++i) {
        [arguments addObject:[NSString stringWithUTF8String:argv[i]]];
    }
    NSString *world = [NSString stringWithUTF8String:folder];
    __block NSString *player = [NSString stringWithUTF8String:session];
    NSString *texture = [NSString stringWithUTF8String:skin];
    NSString *wings = [NSString stringWithUTF8String:cape];
    launching = YES;
    queued = YES;
    CFRunLoopPerformBlock(CFRunLoopGetMain(), kCFRunLoopDefaultMode, ^{
        if (!queued) {
            launching = NO;
            done(0, 0);
            return;
        }
        queued = NO;
        if (app.applicationState != UIApplicationStateActive) {
            launching = NO;
            atomic_store(&progress, -1);
            return;
        }
        if (!game && !horizon_ios_profile(player.UTF8String, texture.UTF8String, wings.UTF8String, slim, saved)) {
            launching = NO;
            atomic_store(&progress, -1);
            return;
        }
        player = nil;
        home = launcher;
        returned = done;
        if (game) [game makeKeyAndVisible];
        launcher.windowLevel = UIWindowLevelNormal + 1;
        UIWindowSceneGeometryPreferencesIOS *landscape =
            [[UIWindowSceneGeometryPreferencesIOS alloc] initWithInterfaceOrientations:UIInterfaceOrientationMaskLandscape];
        [launcher.windowScene requestGeometryUpdateWithPreferences:landscape
            errorHandler:^(NSError *error) { NSLog(@"Game rotation: %@", error.localizedDescription); }];
        static dispatch_once_t once;
        dispatch_once(&once, ^{
            [NSNotificationCenter.defaultCenter addObserverForName:UIApplicationWillResignActiveNotification
                object:nil queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *note) { lastFrame = 0; }];
        });
        lastFrame = intervals = elapsed = 0;
        horizon_ios_launch_observer(present_frame, measure);
        if (game) {
            horizon_ios_resume(world.UTF8String);
            [game.rootViewController.view setNeedsDisplay];
            CFRunLoopWakeUp(CFRunLoopGetMain());
            return;
        }
        const char *args[argc];
        for (int i = 0; i < argc; ++i) args[i] = arguments[i].UTF8String;
        horizon_ios_run(argc, args);
    });
    CFRunLoopWakeUp(CFRunLoopGetMain());
    return 1;
}

static NSMutableDictionary *accounts(void) {
    return [@{(__bridge id)kSecClass: (__bridge id)kSecClassGenericPassword,
              (__bridge id)kSecAttrService: NSBundle.mainBundle.bundleIdentifier,
              (__bridge id)kSecAttrAccount: @"Frogspawn Microsoft accounts"} mutableCopy];
}

int32_t frogspawn_read_accounts(void (*receive)(void *, const uint8_t *, size_t), void *context) {
    @autoreleasepool {
        NSMutableDictionary *query = accounts();
        query[(__bridge id)kSecReturnData] = @YES;
        CFTypeRef result = NULL;
        OSStatus status = SecItemCopyMatching((__bridge CFDictionaryRef)query, &result);
        if (status == errSecItemNotFound) return 0;
        if (status != errSecSuccess) return status;
        NSData *data = CFBridgingRelease(result);
        if (!data.length) return errSecDecode;
        receive(context, data.bytes, data.length);
        return 0;
    }
}

int32_t frogspawn_save_accounts(const uint8_t *bytes, size_t length) {
    @autoreleasepool {
        NSMutableDictionary *query = accounts();
        if (!length) {
            OSStatus status = SecItemDelete((__bridge CFDictionaryRef)query);
            return status == errSecItemNotFound ? 0 : status;
        }
        NSDictionary *change = @{(__bridge id)kSecValueData: [NSData dataWithBytes:bytes length:length]};
        OSStatus status = SecItemUpdate((__bridge CFDictionaryRef)query, (__bridge CFDictionaryRef)change);
        if (status != errSecItemNotFound) return status;
        [query addEntriesFromDictionary:change];
        query[(__bridge id)kSecAttrAccessible] = (__bridge id)kSecAttrAccessibleWhenUnlockedThisDeviceOnly;
        return SecItemAdd((__bridge CFDictionaryRef)query, NULL);
    }
}
