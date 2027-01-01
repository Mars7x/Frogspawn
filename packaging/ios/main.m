// Local Rust Edition device probe. UIKit owns the scene, Horizon owns the
// rendering window and event loop once Play is pressed.
#import <UIKit/UIKit.h>

extern void horizon_ios_run(int argc, const char *const *argv) __attribute__((noreturn));

static NSDictionary *metadata(NSURL *root, NSString *file) {
    NSData *data = [NSData dataWithContentsOfURL:[root URLByAppendingPathComponent:file]];
    id result = data ? [NSJSONSerialization JSONObjectWithData:data options:0 error:nil] : nil;
    return [result isKindOfClass:NSDictionary.class] ? result : nil;
}

static BOOL ready(NSURL *root) {
    NSDictionary *manifest = metadata(root, @"horizon-resources.json");
    NSDictionary *prepared = metadata(root, @"horizon-prepare.json");
    return [manifest[@"minecraft"] isEqual:@"26.4.1"] && [manifest[@"schema"] isEqual:@7] &&
        [prepared[@"output_version"] isEqual:@6] &&
        [NSFileManager.defaultManager isReadableFileAtPath:[root URLByAppendingPathComponent:@"items.json"].path];
}

@interface Launcher : UIViewController
@property(nonatomic, strong) UILabel *message;
@property(nonatomic, strong) UIButton *play;
@end

@implementation Launcher
- (void)viewDidLoad {
    [super viewDidLoad];
    self.view.backgroundColor = UIColor.systemBackgroundColor;
    UILabel *title = [UILabel new];
    title.font = [UIFont preferredFontForTextStyle:UIFontTextStyleTitle1];
    title.adjustsFontForContentSizeCategory = YES;
    title.text = @"Rust Edition";
    title.textAlignment = NSTextAlignmentCenter;
    self.message = [UILabel new];
    self.message.font = [UIFont preferredFontForTextStyle:UIFontTextStyleBody];
    self.message.adjustsFontForContentSizeCategory = YES;
    self.message.numberOfLines = 0;
    self.message.textAlignment = NSTextAlignmentCenter;
    self.message.text = @"Horizon · Minecraft 26.4.1 · Offline test";
    UIButtonConfiguration *config = UIButtonConfiguration.filledButtonConfiguration;
    config.title = @"Play";
    config.cornerStyle = UIButtonConfigurationCornerStyleCapsule;
    self.play = [UIButton buttonWithConfiguration:config primaryAction:nil];
    [self.play addTarget:self action:@selector(startGame) forControlEvents:UIControlEventTouchUpInside];
    UIStackView *stack = [[UIStackView alloc] initWithArrangedSubviews:@[title, self.message, self.play]];
    stack.axis = UILayoutConstraintAxisVertical;
    stack.spacing = 16;
    stack.translatesAutoresizingMaskIntoConstraints = NO;
    [self.view addSubview:stack];
    UILayoutGuide *area = self.view.safeAreaLayoutGuide;
    [NSLayoutConstraint activateConstraints:@[
        [stack.centerXAnchor constraintEqualToAnchor:area.centerXAnchor],
        [stack.centerYAnchor constraintEqualToAnchor:area.centerYAnchor],
        [stack.widthAnchor constraintEqualToAnchor:area.widthAnchor multiplier:0.72],
        [self.play.heightAnchor constraintGreaterThanOrEqualToConstant:44],
    ]];
}

- (void)startGame {
    NSFileManager *files = NSFileManager.defaultManager;
    NSURL *docs = [files URLsForDirectory:NSDocumentDirectory inDomains:NSUserDomainMask].firstObject;
    NSURL *bundled = [NSBundle.mainBundle.resourceURL URLByAppendingPathComponent:@"GameData" isDirectory:YES];
    NSURL *resources = ready(bundled) ? bundled : [docs URLByAppendingPathComponent:@"resources" isDirectory:YES];
    if (!ready(resources)) {
        self.message.text = @"Game data is missing or incomplete. Install the personal IPA prepared by Frogspawn for Minecraft 26.4.1.";
        return;
    }
    NSURL *game = [docs URLByAppendingPathComponent:@"Rust Edition/game" isDirectory:YES];
    NSURL *home = [game URLByAppendingPathComponent:@".horizon" isDirectory:YES];
    NSError *error = nil;
    if (![files createDirectoryAtURL:home withIntermediateDirectories:YES attributes:nil error:&error] ||
        ![files changeCurrentDirectoryPath:game.path]) {
        self.message.text = error.localizedDescription ?: @"Couldn’t open the game folder.";
        return;
    }
    self.play.enabled = NO;
    self.message.text = @"Opening Horizon…";
    // Leave the UIKit action callback before entering the embedded run loop.
    CFRunLoopPerformBlock(CFRunLoopGetMain(), kCFRunLoopDefaultMode, ^{
        if (self.view.window.windowScene.activationState != UISceneActivationStateForegroundActive) {
            self.play.enabled = YES;
            self.message.text = @"Tap Play to continue.";
            return;
        }
        const char *args[] = {
            "--resources", resources.fileSystemRepresentation,
            "--game-dir", game.fileSystemRepresentation,
            "--home", home.fileSystemRepresentation,
            "--developer-single-player"
        };
        horizon_ios_run((int)(sizeof(args) / sizeof(*args)), args);
    });
    CFRunLoopWakeUp(CFRunLoopGetMain());
}
@end

@interface Scene : UIResponder <UIWindowSceneDelegate>
@property(nonatomic, strong) UIWindow *window;
@end
@implementation Scene
- (void)scene:(UIScene *)scene willConnectToSession:(UISceneSession *)session
      options:(UISceneConnectionOptions *)options {
    self.window = [[UIWindow alloc] initWithWindowScene:(UIWindowScene *)scene];
    self.window.rootViewController = [Launcher new];
    [self.window makeKeyAndVisible];
}
@end

@interface App : UIResponder <UIApplicationDelegate>
@end
@implementation App
- (UISceneConfiguration *)application:(UIApplication *)app
    configurationForConnectingSceneSession:(UISceneSession *)session
    options:(UISceneConnectionOptions *)options {
    UISceneConfiguration *config = [[UISceneConfiguration alloc] initWithName:nil sessionRole:session.role];
    config.delegateClass = Scene.class;
    return config;
}
@end

int main(int argc, char **argv) {
    @autoreleasepool {
        return UIApplicationMain(argc, argv, nil, NSStringFromClass(App.class));
    }
}
