#import <Cocoa/Cocoa.h>

// 由 Rust 侧导出：查询 / 切换 Web 服务、打开面板、退出。
extern int rustdeck_web_running(void);
extern void rustdeck_toggle_web(void);
extern void rustdeck_open_panel(void);
extern void rustdeck_open_settings(void);
extern void rustdeck_quit(void);

@interface DeckMenuBar : NSObject
@property(nonatomic, strong) NSStatusItem *statusItem;
@property(nonatomic, strong) NSMenuItem *statusLine;
@property(nonatomic, strong) NSMenuItem *toggleItem;
- (void)refresh;
- (void)scheduleRefresh;
- (void)toggleWeb:(id)sender;
- (void)openPanel:(id)sender;
- (void)openSettings:(id)sender;
- (void)quitApp:(id)sender;
@end

static NSInteger gLastState = -1;

@implementation DeckMenuBar

- (void)refresh {
    BOOL running = rustdeck_web_running() != 0;
    NSInteger state = running ? 1 : 0;
    // 状态未变化时不重设标题，避免每秒无谓重绘
    if (state == gLastState) {
        return;
    }
    gLastState = state;
    self.statusItem.button.title = running ? @"RustDeck ●" : @"RustDeck ○";
    self.statusLine.title = running ? @"状态：Web 服务运行中" : @"状态：Web 服务已停止";
    self.toggleItem.title = running ? @"关闭 Web 服务" : @"启动 Web 服务";
}

/// 启动或切换后，在短时间内多次刷新，覆盖异步绑定/停止的完成时刻。
- (void)scheduleRefresh {
    [self performSelector:@selector(refresh) withObject:nil afterDelay:0.15];
    [self performSelector:@selector(refresh) withObject:nil afterDelay:0.6];
    [self performSelector:@selector(refresh) withObject:nil afterDelay:1.5];
}

- (void)toggleWeb:(id)sender {
    rustdeck_toggle_web();
    [self scheduleRefresh];
}

- (void)openPanel:(id)sender {
    rustdeck_open_panel();
}

- (void)openSettings:(id)sender {
    rustdeck_open_settings();
}

- (void)quitApp:(id)sender {
    rustdeck_quit();
}

@end

static DeckMenuBar *gMenuBar = nil;

void rustdeck_menubar_start(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];

        DeckMenuBar *bar = [[DeckMenuBar alloc] init];
        gMenuBar = bar;

        NSStatusBar *statusBar = [NSStatusBar systemStatusBar];
        NSStatusItem *item = [statusBar statusItemWithLength:NSVariableStatusItemLength];
        item.button.title = @"RustDeck ○";
        item.button.toolTip = @"RustDeck 控制台";
        bar.statusItem = item;

        NSMenu *menu = [[NSMenu alloc] initWithTitle:@"RustDeck"];

        NSMenuItem *statusLine =
            [[NSMenuItem alloc] initWithTitle:@"状态：Web 服务已停止" action:nil keyEquivalent:@""];
        statusLine.enabled = NO;
        [menu addItem:statusLine];
        bar.statusLine = statusLine;

        [menu addItem:[NSMenuItem separatorItem]];

        NSMenuItem *toggle =
            [[NSMenuItem alloc] initWithTitle:@"启动 Web 服务" action:@selector(toggleWeb:) keyEquivalent:@""];
        toggle.target = bar;
        [menu addItem:toggle];
        bar.toggleItem = toggle;

        NSMenuItem *open =
            [[NSMenuItem alloc] initWithTitle:@"打开控制面板" action:@selector(openPanel:) keyEquivalent:@""];
        open.target = bar;
        [menu addItem:open];

        NSMenuItem *settings =
            [[NSMenuItem alloc] initWithTitle:@"设置（二维码）" action:@selector(openSettings:) keyEquivalent:@""];
        settings.target = bar;
        [menu addItem:settings];

        [menu addItem:[NSMenuItem separatorItem]];

        NSMenuItem *quit =
            [[NSMenuItem alloc] initWithTitle:@"退出 RustDeck" action:@selector(quitApp:) keyEquivalent:@"q"];
        quit.target = bar;
        [menu addItem:quit];

        item.menu = menu;

        [bar scheduleRefresh];

        [NSApp run];
    }
}
