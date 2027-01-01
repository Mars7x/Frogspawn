// Skaera owns UIApplicationMain and the scene. Only the handoff to Horizon
// needs UIKit and Core Foundation, and it must leave the original touch event.
#import <UIKit/UIKit.h>

extern void horizon_ios_run(int argc, const char *const *argv) __attribute__((noreturn));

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
    NSMutableArray<NSString *> *arguments = [NSMutableArray arrayWithCapacity:argc];
    for (int i = 0; i < argc; ++i) {
        [arguments addObject:[NSString stringWithUTF8String:argv[i]]];
    }
    launching = YES;
    CFRunLoopPerformBlock(CFRunLoopGetMain(), kCFRunLoopDefaultMode, ^{
        if (app.applicationState != UIApplicationStateActive) {
            launching = NO;
            return;
        }
        const char *args[argc];
        for (int i = 0; i < argc; ++i) args[i] = arguments[i].UTF8String;
        horizon_ios_run(argc, args);
    });
    CFRunLoopWakeUp(CFRunLoopGetMain());
    return 1;
}
