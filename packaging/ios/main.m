// Skaera owns UIApplicationMain and the scene. Only the handoff to Horizon
// needs UIKit and Core Foundation, and it must leave the original touch event.
#import <UIKit/UIKit.h>
#import <stdatomic.h>

extern void horizon_ios_run(int argc, const char *const *argv) __attribute__((noreturn));

extern void horizon_ios_launch_observer(void (*report)(float));

// The launcher remains visible above the game's normal-level window without
// taking key status back from it. The runtime notifies us on the main thread.
static UIWindow *cover;
static _Atomic(float) progress;
float frogspawn_load_progress(void) {
    float current = atomic_load(&progress);
    if (current < 0) atomic_store(&progress, 0);
    return current;
}

static void present_frame(float fraction) {
    if (fraction > atomic_load(&progress)) atomic_store(&progress, fraction);
    if (fraction < 1 || !cover) return;
    UIWindow *launcher = cover;
    cover = nil;
    [UIView animateWithDuration:UIAccessibilityIsReduceMotionEnabled() ? 0 : 0.18
                     animations:^{ launcher.alpha = 0; }
                     completion:^(BOOL finished) { launcher.hidden = YES; }];
}

const char *frogspawn_documents(void) {
    static NSString *documents;
    if (!documents) {
        documents = [NSFileManager.defaultManager URLsForDirectory:NSDocumentDirectory
            inDomains:NSUserDomainMask].firstObject.path;
    }
    return documents.UTF8String;
}

int frogspawn_launch(int argc, const char *const *argv) {
    static BOOL launching;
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
    launching = YES;
    CFRunLoopPerformBlock(CFRunLoopGetMain(), kCFRunLoopDefaultMode, ^{
        if (app.applicationState != UIApplicationStateActive) {
            launching = NO;
            atomic_store(&progress, -1);
            return;
        }
        cover = launcher;
        launcher.windowLevel = UIWindowLevelNormal + 1;
        UIWindowSceneGeometryPreferencesIOS *landscape =
            [[UIWindowSceneGeometryPreferencesIOS alloc] initWithInterfaceOrientations:UIInterfaceOrientationMaskLandscape];
        [launcher.windowScene requestGeometryUpdateWithPreferences:landscape
            errorHandler:^(NSError *error) { NSLog(@"Game rotation: %@", error.localizedDescription); }];
        horizon_ios_launch_observer(present_frame);
        const char *args[argc];
        for (int i = 0; i < argc; ++i) args[i] = arguments[i].UTF8String;
        horizon_ios_run(argc, args);
    });
    CFRunLoopWakeUp(CFRunLoopGetMain());
    return 1;
}
