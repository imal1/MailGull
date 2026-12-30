#import <AppKit/AppKit.h>
#import <Security/Security.h>
#import <CoreServices/CoreServices.h>
#import <WebKit/WebKit.h>
#import <UserNotifications/UserNotifications.h>
#import <Quartz/Quartz.h>
#import <PDFKit/PDFKit.h>
#import <libxml/HTMLparser.h>

static NSString *str(const char *c) {
    return c ? [NSString stringWithUTF8String:c] ?: @"" : @"";
}
static char *copyString(NSString *s) {
    return s ? strdup(s.UTF8String) : NULL;
}
static char *jsonString(id object) {
    NSData *data = [NSJSONSerialization dataWithJSONObject:object options:0 error:nil];
    return data ? copyString([[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding]) : NULL;
}

// GPUI supplies top-left coordinates for the glass controls.
@interface MGChromeItems : NSView
@end
@implementation MGChromeItems
-(BOOL)isFlipped { return YES; }
@end

@interface MGChrome : NSView
@property(nonatomic,strong) NSView *wash, *pane, *search, *smart;
@property(nonatomic) BOOL dark;
@property(nonatomic) uint8_t level;
@end

@implementation MGChrome
// GPUI positions the close button and preserves the current spacing on resize.
// Keep the system controls and their full click areas at all three breakpoints.
-(void)alignWindowButtons {
    __auto_type window = self.window;
    if (!window || (window.styleMask & NSWindowStyleMaskFullScreen)) return;
    CGFloat width = NSWidth(window.contentView.bounds);
    CGFloat step = width <= 900 ? 15 : width <= 1080 ? 18 : 20;
    NSButton *close = [window standardWindowButton:NSWindowCloseButton];
    NSButton *minimize = [window standardWindowButton:NSWindowMiniaturizeButton];
    NSButton *zoom = [window standardWindowButton:NSWindowZoomButton];
    if (!close || !minimize || !zoom || NSWidth(close.frame) >= step ||
        close.superview != minimize.superview || close.superview != zoom.superview) return;
    // Scale the system glyphs in local coordinates. Keep the full native
    // frames, actions and tracking areas for all three window controls.
    CGFloat diameter = width <= 900 ? 10 : 12;
    for (NSButton *button in @[close, minimize, zoom]) {
        CGFloat side = NSWidth(button.frame);
        if (side <= diameter || side != NSHeight(button.frame)) continue;
        CGFloat extent = side * side / diameter;
        if (fabs(NSWidth(button.bounds) - extent) > .001) {
            [button setBoundsSize:NSMakeSize(extent, extent)];
            [button updateTrackingAreas];
        }
    }
    CGFloat x = NSMinX(close.frame);
    if (NSMinX(minimize.frame) == x + step && NSMinX(zoom.frame) == x + step * 2) return;
    [minimize setFrameOrigin:NSMakePoint(x + step, NSMinY(minimize.frame))];
    [zoom setFrameOrigin:NSMakePoint(x + step * 2, NSMinY(zoom.frame))];
    [minimize updateTrackingAreas];
    [zoom updateTrackingAreas];
}
-(void)viewDidMoveToWindow {
    [super viewDidMoveToWindow];
    [self alignWindowButtons];
}
-(NSView *)surface:(CGFloat)radius interactive:(BOOL)interactive {
#if __MAC_OS_X_VERSION_MAX_ALLOWED >= 260000
    if (@available(macOS 26.0, *)) {
        NSGlassEffectView *glass = [NSGlassEffectView new];
        // Standard regular glass diffuses the backdrop while keeping translucency clear.
        glass.style = NSGlassEffectViewStyleRegular;
        glass.cornerRadius = radius;
#if __MAC_OS_X_VERSION_MAX_ALLOWED >= 270000
        if (@available(macOS 27.0, *)) glass.effectIsInteractive = interactive;
#endif
        return glass;
    }
#endif
    NSVisualEffectView *material = [NSVisualEffectView new];
    material.material = interactive ? NSVisualEffectMaterialHeaderView : NSVisualEffectMaterialSidebar;
    material.blendingMode = interactive ? NSVisualEffectBlendingModeWithinWindow
                                        : NSVisualEffectBlendingModeBehindWindow;
    if (!interactive) material.state = NSVisualEffectStateActive;
    material.wantsLayer = YES;
    material.layer.cornerRadius = radius;
    material.layer.masksToBounds = YES;
    return material;
}
-(instancetype)initWithFrame:(NSRect)rect {
    if (!(self = [super initWithFrame:rect])) return nil;
    NSAutoresizingMaskOptions fill = NSViewWidthSizable | NSViewHeightSizable;
    // The design's .wall is outside #window. Keep the real desktop visible
    // through one uninterrupted material behind the toolbar and navigation.
    _pane = [self surface:0 interactive:NO];
    [self addSubview:_pane];
    _wash = [[NSView alloc] initWithFrame:self.bounds];
    _wash.wantsLayer = YES;
    _wash.autoresizingMask = fill;
    [self addSubview:_wash];
    MGChromeItems *items = [[MGChromeItems alloc] initWithFrame:self.bounds];
    items.autoresizingMask = fill;
    NSView *host = items;
#if __MAC_OS_X_VERSION_MAX_ALLOWED >= 260000
    if (@available(macOS 26.0, *)) {
        NSGlassEffectContainerView *group = [[NSGlassEffectContainerView alloc] initWithFrame:self.bounds];
        group.contentView = items;
        group.autoresizingMask = fill;
        host = group;
    }
#endif
    [self addSubview:host];
    _search = [self surface:17 interactive:YES];
    _smart = [self surface:16 interactive:YES];
    [items addSubview:_search];
    [items addSubview:_smart];
    [NSWorkspace.sharedWorkspace.notificationCenter addObserver:self selector:@selector(updateTint:)
        name:NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification object:nil];
    return self;
}
-(void)updateTint:(NSNotification *)notification {
    NSWorkspace *workspace = NSWorkspace.sharedWorkspace;
    BOOL solid = workspace.accessibilityDisplayShouldReduceTransparency ||
                 workspace.accessibilityDisplayShouldIncreaseContrast;
    BOOL glass = !solid && self.level > 0;
    self.pane.hidden = !glass;
    // Match Gitaa's Standard Liquid Glass backdrop: Regular glass plus a neutral
    // contrast wash (white 0.42 in light mode, black 0.55 in dark mode), solid when disabled.
#if __MAC_OS_X_VERSION_MAX_ALLOWED >= 260000
    if (@available(macOS 26.0, *)) {
        ((NSGlassEffectView *)self.pane).tintColor = nil;
    }
#endif
    NSColor *color;
    if (!glass) {
        color = self.dark ? [NSColor colorWithSRGBRed:0.141 green:0.161 blue:0.196 alpha:1.0]
                          : [NSColor colorWithSRGBRed:0.965 green:0.973 blue:0.984 alpha:1.0];
    } else if (self.dark) {
        color = [NSColor colorWithSRGBRed:0.0 green:0.0 blue:0.0 alpha:0.55];
    } else {
        color = [NSColor colorWithSRGBRed:1.0 green:1.0 blue:1.0 alpha:0.42];
    }
    self.wash.layer.backgroundColor = color.CGColor;
}
-(void)dealloc {
    [NSWorkspace.sharedWorkspace.notificationCenter removeObserver:self];
}
@end

void *mg_chrome_create(void) {
    if (!NSThread.isMainThread || !NSApp) return NULL;
    return (__bridge_retained void *)[[MGChrome alloc] initWithFrame:NSZeroRect];
}
void mg_chrome_update(void *ptr, const float *frames, float radius, bool dark, uint8_t level) {
    MGChrome *view = (__bridge MGChrome *)ptr;
    [view alignWindowButtons];
    if (!view.appearance || view.dark != dark || view.level != level) {
        view.dark = dark;
        view.level = level;
        view.appearance = [NSAppearance appearanceNamed:dark ? NSAppearanceNameDarkAqua : NSAppearanceNameAqua];
        [view updateTint:nil];
    }
    if (view.wash.layer.cornerRadius != radius) {
        view.wash.layer.cornerRadius = radius;
#if __MAC_OS_X_VERSION_MAX_ALLOWED >= 260000
        if (@available(macOS 26.0, *)) ((NSGlassEffectView *)view.pane).cornerRadius = radius;
        else
#endif
        view.pane.layer.cornerRadius = radius;
    }
    for (NSView *item in @[view.pane, view.search, view.smart]) {
        NSRect rect = NSMakeRect(frames[0], frames[1], frames[2], frames[3]);
        if (!NSEqualRects(rect, item.frame)) {
            item.frame = rect;
#if __MAC_OS_X_VERSION_MAX_ALLOWED >= 260000
            if (@available(macOS 26.0, *)) {
                if (item != view.pane) ((NSGlassEffectView *)item).cornerRadius = rect.size.height * .5;
            }
#endif
        }
        frames += 4;
    }
}
void mg_chrome_destroy(void *ptr) {
    CFBridgingRelease(ptr);
}

// One callback queue per request. The Rust receiver and byte slice stay alive
// until completion, including the last delegate callback on a cancelled task.
typedef bool (*Receiver)(void *, const uint8_t *, size_t, int);
@interface MGTransport : NSObject<NSURLSessionDataDelegate>
@property(nonatomic) Receiver receive;
@property(nonatomic) void *context;
@property(nonatomic) int status;
@property(nonatomic,copy) NSString *location;
@property(nonatomic,strong) dispatch_semaphore_t done;
@property(nonatomic,strong) NSError *error;
@end
@implementation MGTransport
-(void)URLSession:(NSURLSession *)session task:(NSURLSessionTask *)task
 willPerformHTTPRedirection:(NSHTTPURLResponse *)response newRequest:(NSURLRequest *)request
 completionHandler:(void (^)(NSURLRequest *))handler {
    _status = (int)response.statusCode;
    _location = request.URL.absoluteString ?: response.allHeaderFields[@"Location"];
    handler(nil);
}
-(void)URLSession:(NSURLSession *)session dataTask:(NSURLSessionDataTask *)task
 didReceiveResponse:(NSURLResponse *)response completionHandler:(void (^)(NSURLSessionResponseDisposition))handler {
    _status = (int)((NSHTTPURLResponse*)response).statusCode;
    handler(NSURLSessionResponseAllow);
}
-(void)URLSession:(NSURLSession *)session dataTask:(NSURLSessionDataTask *)task didReceiveData:(NSData *)data {
    if (data.length && !_receive(_context,data.bytes,data.length,_status)) [task cancel];
}
-(void)URLSession:(NSURLSession *)session task:(NSURLSessionTask *)task didCompleteWithError:(NSError *)error {
    _error = error;
    dispatch_semaphore_signal(_done);
}
@end
int mg_http(const char *method,const char *url,const char *token,const char *type,
            const uint8_t *payload,size_t length,Receiver receive,void *ctx, bool local) {
    @autoreleasepool {
        NSURL *target = [NSURL URLWithString:str(url)];
        if (!target) return -1;
        NSMutableURLRequest *r = [NSMutableURLRequest requestWithURL:target];
        r.HTTPMethod = str(method);
        if (length) r.HTTPBody = [NSData dataWithBytes:payload length:length];
        if (token && token[0]) [r setValue:[@"Bearer " stringByAppendingString:str(token)] forHTTPHeaderField:@"Authorization"];
        if (type && type[0]) [r setValue:str(type) forHTTPHeaderField:@"Content-Type"];
        NSURLSessionConfiguration *cfg=NSURLSessionConfiguration.ephemeralSessionConfiguration;
        cfg.HTTPShouldSetCookies=NO;
        cfg.HTTPShouldUsePipelining=NO;
        cfg.URLCache=nil;
        cfg.HTTPCookieStorage=nil;
        cfg.URLCredentialStorage=nil;
        cfg.requestCachePolicy=NSURLRequestReloadIgnoringLocalCacheData;
        cfg.timeoutIntervalForRequest=local ? 90.0 : 35.0;
        cfg.timeoutIntervalForResource=local ? 300.0 : 120.0;
        if (local) cfg.connectionProxyDictionary=@{@"HTTPEnable":@NO,@"HTTPSEnable":@NO,@"SOCKSEnable":@NO,@"ProxyAutoConfigEnable":@NO};
        MGTransport *delegate = [MGTransport new];
        delegate.receive=receive;delegate.context=ctx;delegate.done=dispatch_semaphore_create(0);
        NSURLSession *session=[NSURLSession sessionWithConfiguration:cfg delegate:delegate delegateQueue:nil];
        [[session dataTaskWithRequest:r] resume];
        dispatch_semaphore_wait(delegate.done, DISPATCH_TIME_FOREVER);
        [session finishTasksAndInvalidate];
        return delegate.error ? -(int)labs(delegate.error.code) : delegate.status;
    }
}
int mg_fetch(const char *url,const char *accept,const char *agent,
             Receiver receive,void *ctx,char **location,bool local) {
    @autoreleasepool {
        NSURL *target = [NSURL URLWithString:str(url)];
        if (!target) return -1;
        NSMutableURLRequest *r = [NSMutableURLRequest requestWithURL:target];
        r.HTTPMethod = @"GET";
        if (accept && accept[0]) [r setValue:str(accept) forHTTPHeaderField:@"Accept"];
        if (agent && agent[0]) [r setValue:str(agent) forHTTPHeaderField:@"User-Agent"];
        if ([target.host.lowercaseString isEqualToString:@"api.github.com"])
            [r setValue:@"2022-11-28" forHTTPHeaderField:@"X-GitHub-Api-Version"];
        NSURLSessionConfiguration *cfg=NSURLSessionConfiguration.ephemeralSessionConfiguration;
        cfg.HTTPShouldSetCookies=NO;
        cfg.HTTPShouldUsePipelining=NO;
        cfg.URLCache=nil;
        cfg.HTTPCookieStorage=nil;
        cfg.URLCredentialStorage=nil;
        cfg.requestCachePolicy=NSURLRequestReloadIgnoringLocalCacheData;
        cfg.timeoutIntervalForRequest=30.0;
        cfg.timeoutIntervalForResource=180.0;
        if (local) cfg.connectionProxyDictionary=@{@"HTTPEnable":@NO,@"HTTPSEnable":@NO,@"SOCKSEnable":@NO,@"ProxyAutoConfigEnable":@NO};
        MGTransport *delegate = [MGTransport new];
        delegate.receive=receive;delegate.context=ctx;delegate.done=dispatch_semaphore_create(0);
        NSURLSession *session=[NSURLSession sessionWithConfiguration:cfg delegate:delegate delegateQueue:nil];
        [[session dataTaskWithRequest:r] resume];
        dispatch_semaphore_wait(delegate.done, DISPATCH_TIME_FOREVER);
        [session finishTasksAndInvalidate];
        if (location && delegate.location.length) *location = copyString(delegate.location);
        return delegate.error ? -(int)labs(delegate.error.code) : delegate.status;
    }
}
static NSURLSession *sharedImageSession(void) {
    static NSURLSession *session = nil;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        NSURLSessionConfiguration *cfg = NSURLSessionConfiguration.ephemeralSessionConfiguration;
        cfg.HTTPShouldSetCookies = NO;
        cfg.URLCache = nil;
        cfg.HTTPCookieStorage = nil;
        cfg.URLCredentialStorage = nil;
        cfg.requestCachePolicy = NSURLRequestReloadIgnoringLocalCacheData;
        cfg.timeoutIntervalForRequest = 15.0;
        cfg.timeoutIntervalForResource = 45.0;
        cfg.HTTPMaximumConnectionsPerHost = 6;
        session = [NSURLSession sessionWithConfiguration:cfg];
    });
    return session;
}
int mg_fetch_image(const char *url, Receiver receive, void *ctx, char **location) {
    @autoreleasepool {
        NSURL *target = [NSURL URLWithString:str(url)];
        if (!target) return -1;
        NSMutableURLRequest *r = [NSMutableURLRequest requestWithURL:target];
        r.HTTPMethod = @"GET";
        [r setValue:@"image/avif,image/webp,image/png,image/jpeg,image/gif,*/*;q=0.5" forHTTPHeaderField:@"Accept"];
        [r setValue:@"Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)" forHTTPHeaderField:@"User-Agent"];
        MGTransport *delegate = [MGTransport new];
        delegate.receive = receive;
        delegate.context = ctx;
        delegate.done = dispatch_semaphore_create(0);
        NSURLSessionDataTask *task = [sharedImageSession() dataTaskWithRequest:r];
        task.delegate = delegate;
        [task resume];
        dispatch_semaphore_wait(delegate.done, DISPATCH_TIME_FOREVER);
        if (location && delegate.location.length) *location = copyString(delegate.location);
        return delegate.error ? -(int)labs(delegate.error.code) : delegate.status;
    }
}
int mg_secret(const char *account,const char *value,char **result,int op) {
    @autoreleasepool {
        NSMutableDictionary *q=[@{(__bridge id)kSecClass:(__bridge id)kSecClassGenericPassword,
            (__bridge id)kSecAttrService:@"app.mailgull.mac",
            (__bridge id)kSecAttrAccount:str(account),
            (__bridge id)kSecAttrSynchronizable:@NO} mutableCopy];
        if(op==2) return (int)SecItemDelete((__bridge CFDictionaryRef)q);
        if(op==1){
            NSData *bytes=[str(value) dataUsingEncoding:NSUTF8StringEncoding];
            NSDictionary *changes=@{(__bridge id)kSecValueData:bytes};
            OSStatus code=SecItemUpdate((__bridge CFDictionaryRef)q,(__bridge CFDictionaryRef)changes);
            if(code!=errSecItemNotFound) return (int)code;
            q[(__bridge id)kSecValueData]=bytes;
            q[(__bridge id)kSecAttrAccessible]=(__bridge id)kSecAttrAccessibleWhenUnlockedThisDeviceOnly;
            return (int)SecItemAdd((__bridge CFDictionaryRef)q,NULL);
        }
        q[(__bridge id)kSecReturnData]=@YES;
        q[(__bridge id)kSecMatchLimit]=(__bridge id)kSecMatchLimitOne;
        CFTypeRef item=NULL;
        OSStatus code=SecItemCopyMatching((__bridge CFDictionaryRef)q,&item);
        if(code==errSecSuccess && item){
            NSData *bytes=CFBridgingRelease(item);
            *result=copyString([[NSString alloc] initWithData:bytes encoding:NSUTF8StringEncoding]);
        }
        return (int)code;
    }
}
// Do not run a nested AppKit event loop inside the GPUI mouse handler.
// Each panel owns its completion until it returns a selection or cancellation.
typedef void (*PanelDone)(void *, char *);
void mg_pick(const char *title,bool single,void *ctx,PanelDone done) {
    @autoreleasepool {
        NSOpenPanel *p=[NSOpenPanel openPanel];
        if(!p){done(ctx,NULL);return;}
        p.title=str(title);p.allowsMultipleSelection=!single;p.canChooseDirectories=NO;
        [p beginWithCompletionHandler:^(NSModalResponse result){
            done(ctx,result==NSModalResponseOK ? jsonString([p.URLs valueForKey:@"path"]) : NULL);
        }];
    }
}
void mg_save(const char *file,void *ctx,PanelDone done){
    @autoreleasepool {
        NSSavePanel *p=[NSSavePanel savePanel];
        if(!p){done(ctx,NULL);return;}
        p.nameFieldStringValue=str(file);
        [p beginWithCompletionHandler:^(NSModalResponse result){
            done(ctx,result==NSModalResponseOK ? copyString(p.URL.path) : NULL);
        }];
    }
}
bool mg_open_url(const char *url){
    @autoreleasepool {
        NSURL *target=[NSURL URLWithString:str(url)];
        return target && [NSWorkspace.sharedWorkspace openURL:target];
    }
}
void mg_badge(int count){
    @autoreleasepool {
        NSApp.dockTile.badgeLabel=count>0?[NSString stringWithFormat:@"%d",count]:nil;
    }
}

// The gull and envelope from scripts/icon.swift, separated by a wider gap at menu size.
static NSImage *menuIcon(void) {
    NSImage *image = [NSImage imageWithSize:NSMakeSize(20, 16) flipped:NO drawingHandler:^BOOL(NSRect rect) {
        (void)rect;
        NSBezierPath *path = [NSBezierPath bezierPath];
        [path moveToPoint:NSMakePoint(0, 13)];
        [path curveToPoint:NSMakePoint(10, 10) controlPoint1:NSMakePoint(4, 14) controlPoint2:NSMakePoint(8, 12.5)];
        [path curveToPoint:NSMakePoint(20, 14) controlPoint1:NSMakePoint(12.5, 12.5) controlPoint2:NSMakePoint(17, 14.5)];
        [path lineToPoint:NSMakePoint(10, 5.5)];
        [path closePath];
        [path moveToPoint:NSMakePoint(2, 9.5)];
        [path lineToPoint:NSMakePoint(10, 3.5)];
        [path lineToPoint:NSMakePoint(18, 10.25)];
        [path lineToPoint:NSMakePoint(18, 4)];
        [path curveToPoint:NSMakePoint(16, 2) controlPoint1:NSMakePoint(18, 3) controlPoint2:NSMakePoint(17, 2)];
        [path lineToPoint:NSMakePoint(4, 2)];
        [path curveToPoint:NSMakePoint(2, 4) controlPoint1:NSMakePoint(3, 2) controlPoint2:NSMakePoint(2, 3)];
        [path closePath];
        [NSColor.blackColor setFill];
        [path fill];
        return YES;
    }];
    image.template = YES;
    return image;
}

typedef void (*MGMenuAction)(void *, int);
@interface MGMenuBar : NSObject
@property(nonatomic, strong) NSStatusItem *item;
@property(nonatomic, strong) NSMenuItem *summary, *refresh, *outbox;
@property(nonatomic) MGMenuAction send;
@property(nonatomic) void *context;
@end

@implementation MGMenuBar
-(void)choose:(NSMenuItem *)sender {
    if (self.send) self.send(self.context, (int)sender.tag);
}
-(NSMenuItem *)add:(NSString *)title tag:(NSInteger)tag symbol:(NSString *)symbol key:(NSString *)key {
    NSMenuItem *entry = [self.item.menu addItemWithTitle:title action:@selector(choose:) keyEquivalent:key];
    entry.tag = tag;
    entry.target = self;
    if (symbol) entry.image = [NSImage imageWithSystemSymbolName:symbol accessibilityDescription:nil];
    return entry;
}
@end

void *mg_menu_create(MGMenuAction send, void *context) {
    if (!NSThread.isMainThread || !NSApp) return NULL;
    MGMenuBar *bar = [MGMenuBar new];
    bar.item = [NSStatusBar.systemStatusBar statusItemWithLength:NSVariableStatusItemLength];
    NSStatusBarButton *button = bar.item.button;
    if (!button) {
        if (bar.item) [NSStatusBar.systemStatusBar removeStatusItem:bar.item];
        return NULL;
    }
    bar.send = send;
    bar.context = context;
    button.image = menuIcon();
    button.font = [NSFont monospacedDigitSystemFontOfSize:12 weight:NSFontWeightMedium];
    NSMenu *menu = [[NSMenu alloc] initWithTitle:@"MailGull"];
    menu.autoenablesItems = NO;
    bar.item.menu = menu;
    bar.summary = [NSMenuItem sectionHeaderWithTitle:@"MailGull"];
    [menu addItem:bar.summary];
    [bar add:@"打开 MailGull" tag:1 symbol:@"macwindow" key:@""];
    [bar add:@"写邮件" tag:2 symbol:@"square.and.pencil" key:@"n"];
    bar.refresh = [bar add:@"刷新邮件" tag:3 symbol:@"arrow.clockwise" key:@""];
    bar.outbox = [bar add:@"发件箱有待处理任务" tag:4 symbol:@"exclamationmark.triangle" key:@""];
    [menu addItem:NSMenuItem.separatorItem];
    [bar add:@"设置…" tag:5 symbol:@"gearshape" key:@""];
    [bar add:@"退出 MailGull" tag:6 symbol:nil key:@"q"];
    return (__bridge_retained void *)bar;
}

void mg_menu_update(void *ptr, const char *title, const char *summary, bool syncing, bool attention) {
    MGMenuBar *bar = (__bridge MGMenuBar *)ptr;
    NSStatusBarButton *button = bar.item.button;
    button.title = str(title);
    button.imagePosition = button.title.length ? NSImageLeading : NSImageOnly;
    bar.summary.title = str(summary);
    bar.refresh.enabled = !syncing;
    bar.outbox.hidden = !attention;
    button.toolTip = [NSString stringWithFormat:@"MailGull · %@%@", bar.summary.title,
                      attention ? @" · 发件箱有待处理任务" : @""];
    [button setAccessibilityLabel:button.toolTip];
}

void mg_menu_destroy(void *ptr) {
    MGMenuBar *bar = CFBridgingRelease(ptr);
    bar.send = NULL;
    bar.item.menu = nil;
    [NSStatusBar.systemStatusBar removeStatusItem:bar.item];
}

void mg_notify(const char *title,const char *body,const char *identifier,double wait){
    @autoreleasepool {
        if(!NSBundle.mainBundle.bundleIdentifier) return;
        UNUserNotificationCenter *center=UNUserNotificationCenter.currentNotificationCenter;
        UNMutableNotificationContent *content=[UNMutableNotificationContent new];
        content.title=str(title);content.body=str(body);
        NSString *key=str(identifier);
        [center requestAuthorizationWithOptions:UNAuthorizationOptionAlert|UNAuthorizationOptionSound
          completionHandler:^(BOOL granted, NSError *err){
            (void)err; if(!granted)return;
            UNNotificationTrigger *when=wait>0 ? [UNTimeIntervalNotificationTrigger triggerWithTimeInterval:MAX(1,wait) repeats:NO] : nil;
            [center addNotificationRequest:[UNNotificationRequest requestWithIdentifier:key content:content trigger:when]
                    withCompletionHandler:nil];
        }];
    }
}
void mg_cancel_notification(const char *identifier) {
    @autoreleasepool {
        if(NSBundle.mainBundle.bundleIdentifier)
            [UNUserNotificationCenter.currentNotificationCenter removePendingNotificationRequestsWithIdentifiers:@[str(identifier)]];
    }
}
static void nodes(xmlNodePtr node, NSMutableArray *out, int level) {
    if(level>128)return;
    for(;node && out.count<120000;node=node->next){
        if(node->type==XML_TEXT_NODE||node->type==XML_CDATA_SECTION_NODE){
            if(node->content)[out addObject:@{@"text":str((const char *)node->content)}];
            continue;
        }
        if(node->type!=XML_ELEMENT_NODE)continue;
        NSString *tag=str((const char*)node->name).lowercaseString;
        NSMutableDictionary *attrs=[NSMutableDictionary dictionary];
        for(xmlAttrPtr a=node->properties;a && attrs.count<40;a=a->next){
            xmlChar *v=xmlGetProp(node,a->name);
            if(v){attrs[str((const char*)a->name).lowercaseString]=str((const char*)v);xmlFree(v);}
        }
        [out addObject:@{@"tag":tag,@"attrs":attrs}];
        nodes(node->children,out,level+1);
        [out addObject:@{@"tag":tag,@"end":@YES}];
    }
}
char *mg_document(const uint8_t *html,size_t length) {
    @autoreleasepool {
        if(length==0||length>8*1024*1024)return NULL;
        htmlDocPtr doc=htmlReadMemory((const char*)html,(int)length,NULL,"UTF-8",
              HTML_PARSE_NONET|HTML_PARSE_NOERROR|HTML_PARSE_NOWARNING|HTML_PARSE_NODEFDTD|HTML_PARSE_COMPACT);
        if(!doc)return NULL;
        NSMutableArray *out=[NSMutableArray array];
        nodes(xmlDocGetRootElement(doc),out,0);
        xmlFreeDoc(doc);
        return jsonString(out);
    }
}
@interface MGPreview : NSObject<WKNavigationDelegate,NSWindowDelegate,QLPreviewPanelDataSource>
@property(nonatomic,strong) NSMutableArray<NSWindow*> *panels;
@property(nonatomic,strong) NSURL *file;
@end
@implementation MGPreview
-(void)windowWillClose:(NSNotification*)notification {[_panels removeObject:notification.object];}
-(void)webView:(WKWebView*)view decidePolicyForNavigationAction:(WKNavigationAction*)action decisionHandler:(void (^)(WKNavigationActionPolicy))decide {
    NSURL *url=action.request.URL;
    if([url.absoluteString isEqualToString:@"about:blank"]&&action.navigationType==WKNavigationTypeOther){decide(WKNavigationActionPolicyAllow);return;}
    decide(WKNavigationActionPolicyCancel);
    if(action.navigationType==WKNavigationTypeLinkActivated && [url.scheme.lowercaseString isEqualToString:@"https"]){
        NSAlert *alert=[NSAlert new];alert.messageText=@"在浏览器中打开外部链接？";
        alert.informativeText=url.absoluteString;
        [alert addButtonWithTitle:@"取消"];[alert addButtonWithTitle:@"打开"];
        if([alert runModal]==NSAlertSecondButtonReturn)[NSWorkspace.sharedWorkspace openURL:url];
    }
}
-(NSInteger)numberOfPreviewItemsInPreviewPanel:(QLPreviewPanel*)panel{return _file?1:0;}
-(id<QLPreviewItem>)previewPanel:(QLPreviewPanel*)panel previewItemAtIndex:(NSInteger)index{return _file;}
@end
static MGPreview *previewController(void) {
    static MGPreview *owner=nil;
    if(!owner){owner=[MGPreview new];owner.panels=[NSMutableArray array];}
    return owner;
}
static void attachBlockRules(WKUserContentController *ucc) {
    static WKContentRuleList *compiled = nil;
    static NSMutableArray<WKUserContentController *> *waiting = nil;
    static BOOL compiling = NO;
    if (compiled) {
        [ucc addContentRuleList:compiled];
        return;
    }
    if (!waiting) waiting = [NSMutableArray array];
    [waiting addObject:ucc];
    if (compiling) return;
    compiling = YES;
    NSString *rules = @"[{\"trigger\":{\"url-filter\":\"^https?://\","
        "\"resource-type\":[\"image\",\"style-sheet\",\"script\",\"font\","
        "\"raw\",\"media\",\"svg-document\",\"popup\",\"ping\",\"fetch\",\"websocket\"]},"
        "\"action\":{\"type\":\"block\"}}]";
    [WKContentRuleListStore.defaultStore
        compileContentRuleListForIdentifier:@"app.mailgull.block-remote.v1"
                     encodedContentRuleList:rules
                          completionHandler:^(WKContentRuleList *list, NSError *err) {
        (void)err;
        if (!list) return;
        compiled = list;
        for (WKUserContentController *pending in waiting) {
            [pending addContentRuleList:list];
        }
        [waiting removeAllObjects];
    }];
}
void mg_html(const char *title,const char *safeHTML) {
    @autoreleasepool {
        WKWebViewConfiguration *config=[WKWebViewConfiguration new];
        config.websiteDataStore=WKWebsiteDataStore.nonPersistentDataStore;
        config.defaultWebpagePreferences.allowsContentJavaScript=NO;
        config.preferences.javaScriptCanOpenWindowsAutomatically=NO;
        attachBlockRules(config.userContentController);
        WKWebView *web=[[WKWebView alloc] initWithFrame:NSMakeRect(0,0,790,710) configuration:config];
        web.navigationDelegate=previewController();
        NSWindow *panel=[[NSWindow alloc] initWithContentRect:web.frame
            styleMask:NSWindowStyleMaskTitled|NSWindowStyleMaskClosable|NSWindowStyleMaskResizable|NSWindowStyleMaskMiniaturizable
            backing:NSBackingStoreBuffered defer:NO];
        panel.title=str(title);
        panel.contentView=web;
        panel.delegate=previewController();
        panel.releasedWhenClosed=NO;
        [previewController().panels addObject:panel];
        [web loadHTMLString:str(safeHTML) baseURL:nil];
        [panel center];[panel makeKeyAndOrderFront:nil];
    }
}

typedef struct {
    uint8_t *bytes;
    size_t len;
    char *mime;
} MGResource;
typedef bool (*MGResourceHandler)(void *ctx, int64_t msgId, const char *key, bool remote, MGResource *out);
typedef void (*MGActionCallback)(void *ctx, const char *action, int64_t msgId, const char *extra);

@interface MGThreadWebView : WKWebView
@property(nonatomic,copy) NSString *remoteToken;
@property(nonatomic,strong) NSSet<NSNumber *> *allowedMsgs;
@property(nonatomic,copy) NSString *pendingPayload;
@property(nonatomic) BOOL shellReady;
@property(nonatomic) float columnOffset, columnPadding, columnTop;
-(void)applyColumn;
@property(nonatomic) BOOL destroyed;
@property(nonatomic) MGResourceHandler resourceHandler;
@property(nonatomic) void *resourceCtx;
@property(nonatomic) MGActionCallback actionCallback;
@property(nonatomic) void *actionCtx;
@end
@implementation MGThreadWebView
-(void)applyColumn {
    if (!self.shellReady || self.destroyed || self.columnPadding <= 0) return;
    [self callAsyncJavaScript:@"const b=document.body.style,t=document.getElementById('mg-thread').style;"
        "b.marginLeft=offset+'px';t.padding=top+'px '+pad+'px '+pad+'px';"
        arguments:@{@"offset":@(self.columnOffset),@"pad":@(self.columnPadding),@"top":@(self.columnTop)}
        inFrame:nil inContentWorld:WKContentWorld.defaultClientWorld completionHandler:nil];
}
@end

@interface MGThreadBridge : NSObject<WKNavigationDelegate, WKURLSchemeHandler, WKScriptMessageHandler>
@property(nonatomic,weak) MGThreadWebView *webView;
@property(nonatomic,strong) NSMutableSet<id<WKURLSchemeTask>> *activeTasks;
@end
@implementation MGThreadBridge
-(instancetype)init {
    if ((self = [super init])) {
        _activeTasks = [NSMutableSet set];
    }
    return self;
}
-(void)flushPayload {
    MGThreadWebView *web = self.webView;
    if (!web || web.destroyed || !web.shellReady || !web.pendingPayload) return;
    NSString *payload = web.pendingPayload;
    web.pendingPayload = nil;
    [web callAsyncJavaScript:@"if (window.__mgRender) window.__mgRender(payload);"
                   arguments:@{@"payload": payload}
                     inFrame:nil
              inContentWorld:WKContentWorld.defaultClientWorld
           completionHandler:nil];
}
-(void)webView:(WKWebView *)view didFinishNavigation:(WKNavigation *)navigation {
    (void)navigation;
    MGThreadWebView *web = self.webView;
    if (!web || web.destroyed) return;
    web.shellReady = YES;
    [web applyColumn];
    [self flushPayload];
}
-(void)webView:(WKWebView *)view decidePolicyForNavigationAction:(WKNavigationAction *)action decisionHandler:(void (^)(WKNavigationActionPolicy))decide {
    [previewController() webView:view decidePolicyForNavigationAction:action decisionHandler:decide];
}
-(void)userContentController:(WKUserContentController *)ucc didReceiveScriptMessage:(WKScriptMessage *)message {
    (void)ucc;
    MGThreadWebView *web = self.webView;
    if (!web || web.destroyed || !web.actionCallback || ![message.body isKindOfClass:NSDictionary.class]) return;
    NSDictionary *d = (NSDictionary *)message.body;
    NSString *act = [d[@"act"] isKindOfClass:NSString.class] ? d[@"act"] : nil;
    if (!act.length) return;
    int64_t msgId = [d[@"id"] isKindOfClass:NSNumber.class] ? [d[@"id"] longLongValue] : 0;
    NSString *extra = [d[@"extra"] isKindOfClass:NSString.class] ? d[@"extra"] : @"";
    web.actionCallback(web.actionCtx, act.UTF8String, msgId, extra.UTF8String);
}
-(void)webView:(WKWebView *)webView startURLSchemeTask:(id<WKURLSchemeTask>)task {
    MGThreadWebView *web = [webView isKindOfClass:MGThreadWebView.class] ? (MGThreadWebView *)webView : nil;
    NSURL *url = task.request.URL;
    if (!web || web.destroyed || !web.resourceHandler || !url) {
        [task didFailWithError:[NSError errorWithDomain:@"app.mailgull.resource" code:403 userInfo:nil]];
        return;
    }
    NSString *scheme = url.scheme.lowercaseString;
    BOOL isRemote = NO;
    NSString *key = nil;
    int64_t msgId = 0;
    if ([scheme isEqualToString:@"mailgull-cid"]) {
        NSArray<NSString *> *parts = url.pathComponents;
        if ([url.host isEqualToString:@"msg"] && parts.count >= 3) {
            msgId = parts[1].longLongValue;
            if ([web.allowedMsgs containsObject:@(msgId)]) {
                key = parts[2];
            }
        }
    } else if ([scheme isEqualToString:@"mailgull-remote"]) {
        NSURLComponents *comps = [NSURLComponents componentsWithURL:url resolvingAgainstBaseURL:NO];
        NSString *u = nil, *t = nil;
        for (NSURLQueryItem *item in comps.queryItems) {
            if ([item.name isEqualToString:@"u"]) u = item.value;
            else if ([item.name isEqualToString:@"t"]) t = item.value;
        }
        if (u.length && t.length && web.remoteToken.length && [t isEqualToString:web.remoteToken]) {
            isRemote = YES;
            key = u;
        }
    }
    if (!key.length) {
        [task didFailWithError:[NSError errorWithDomain:@"app.mailgull.resource" code:403 userInfo:nil]];
        return;
    }
    [self.activeTasks addObject:task];
    MGResourceHandler handler = web.resourceHandler;
    void *ctx = web.resourceCtx;
    NSString *keyCopy = [key copy];
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        MGResource res = {NULL, 0, NULL};
        bool ok = handler(ctx, msgId, keyCopy.UTF8String, isRemote, &res);
        NSData *data = (ok && res.bytes && res.len) ? [NSData dataWithBytes:res.bytes length:res.len] : nil;
        NSString *mime = (ok && res.mime) ? str(res.mime) : nil;
        if (res.bytes) free(res.bytes);
        if (res.mime) free(res.mime);
        dispatch_async(dispatch_get_main_queue(), ^{
            if (![self.activeTasks containsObject:task]) return;
            [self.activeTasks removeObject:task];
            if (data && mime.length) {
                NSDictionary *headers = @{
                    @"Content-Type": mime,
                    @"Content-Length": [NSString stringWithFormat:@"%lu", (unsigned long)data.length],
                    @"Cache-Control": @"no-store",
                };
                NSHTTPURLResponse *resp = [[NSHTTPURLResponse alloc] initWithURL:url statusCode:200
                                                                     HTTPVersion:@"HTTP/1.1" headerFields:headers];
                [task didReceiveResponse:resp];
                [task didReceiveData:data];
                [task didFinish];
            } else {
                [task didFailWithError:[NSError errorWithDomain:@"app.mailgull.resource" code:404 userInfo:nil]];
            }
        });
    });
}
-(void)webView:(WKWebView *)webView stopURLSchemeTask:(id<WKURLSchemeTask>)task {
    (void)webView;
    [self.activeTasks removeObject:task];
}
@end

static NSString *threadShellHtml(void) {
    return @"<!doctype html><html><head><meta charset=utf-8>"
        "<meta name=\"color-scheme\" content=\"light dark\">"
        "<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src mailgull-cid: mailgull-remote: data:; style-src 'unsafe-inline'; form-action 'none'; base-uri 'none'; frame-src 'none'\">"
        "<style>"
        ":root{color-scheme:light;--bg:transparent;--menu-bg:#fdfefe;--subtle:rgba(241,244,248,.82);--dim:#637188;--icons:#405168;--chip:#e0ebfa;--on-chip:#1b4069;--hover:#e4effe;--sel:#c6deff;--border:#dfe6ef;--ink:#212a3b;--muted:#576479;--blue:#1558c8;--bad:#b12a36;--mark-bg:#fdeea7;--mark-ink:#212a3b}"
        ":root[data-theme='dark']{color-scheme:dark;--bg:transparent;--menu-bg:#1c2027;--subtle:rgba(41,49,62,.76);--dim:#abb7c7;--icons:#bdc6d5;--chip:#29313e;--on-chip:#dce8f8;--hover:#29313e;--sel:#244673;--border:#353f4e;--ink:#f3f5fb;--muted:#bdc6d5;--blue:#67b5ff;--bad:#ff9692;--mark-bg:#6e5524;--mark-ink:#fff5cc}"
        "*{box-sizing:border-box}"
        "html,body{margin:0;padding:0;background:var(--bg);color:var(--ink);font:13.5px/1.5 -apple-system,BlinkMacSystemFont,'PingFang SC',sans-serif;-webkit-font-smoothing:antialiased}"
        "html{scrollbar-width:thin;scrollbar-color:transparent transparent;overflow-x:hidden}html:hover{scrollbar-color:var(--border) transparent}"
        "body{container-type:inline-size}"
        "#mg-thread{padding:0 0 22px;max-width:960px;margin:auto}"
        "#mg-thread>*+*{margin-top:14px}"
        "button{cursor:pointer;color:inherit;font:inherit;border:0;padding:0;background:none}"
        "button:focus-visible{outline:2px solid var(--blue);outline-offset:1px}"
        "button:active{background:var(--sel)}"
        "svg{flex:none;display:block;pointer-events:none}"
        ".mg-card{border-top:1px solid var(--border);padding-top:12px}"
        ".mg-hdr{display:flex;align-items:center;gap:8px;cursor:pointer;user-select:none}"
        ".mg-av{width:30px;height:30px;border-radius:50%;display:flex;align-items:center;justify-content:center;color:#fff;font-weight:550;font-size:13px;letter-spacing:0;flex:none;background:linear-gradient(145deg,color-mix(in srgb,var(--a) 70%,white),var(--a));box-shadow:inset 0 1px 2px #ffffff5c}"
        ".mg-meta{min-width:0;flex:1}"
        ".mg-from-row{display:flex;align-items:center;gap:3px;min-width:0}"
        ".mg-from{font-weight:600;font-size:13.5px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}"
        ".mg-sub{font-size:12px;color:var(--dim);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}"
        ".mg-draft{font-size:11.5px;color:var(--bad);margin-top:1px}"
        ".mg-time{font-size:11.5px;color:var(--dim);white-space:nowrap;flex:none}"
        ".mg-link{color:var(--blue);font-size:12px;font-weight:550;min-height:28px;padding:4px 8px;border-radius:999px;overflow-wrap:anywhere}"
        ".mg-link:hover,.mg-tool:hover,.mg-file:hover{background:var(--hover)}"
        ".mg-tool{width:28px;height:28px;border-radius:50%;font-size:15px;display:flex;align-items:center;justify-content:center;color:var(--icons);flex:none}"
        ".mg-details-btn{width:22px;height:22px;color:var(--blue)}"
        ".mg-menu{border:1px solid var(--border);margin:0;padding:5px;background:var(--menu-bg);border-radius:12px;box-shadow:0 8px 28px #17346729;max-height:calc(100vh - 16px);max-width:calc(100vw - 16px);overflow:auto}"
        ".mg-menu .mg-link{width:100%;display:block;text-align:left;color:var(--ink);border-radius:7px;padding:5px 10px}"
        ".mg-details{margin:8px 0;padding:9px 12px;border-radius:9px;background:var(--subtle);font-size:12px;display:flex;flex-direction:column;gap:4px}"
        ".mg-drow{display:flex;gap:8px;align-items:flex-start}"
        ".mg-dk{width:56px;flex:none;color:var(--muted)}"
        ".mg-dv{flex:1;min-width:0;word-break:break-all;cursor:pointer}"
        ".mg-dv:hover{text-decoration:underline}"
        ".mg-privacy{display:flex;flex-wrap:wrap;align-items:center;gap:6px;margin:8px 0 4px;padding:7px 10px;border-radius:9px;background:var(--subtle);border:1px solid var(--border);font-size:11.5px;color:var(--muted)}"
        ".mg-chip-btn,.mg-quote-btn{background:var(--chip);color:var(--on-chip);font-size:11.5px;font-weight:500;padding:4px 8px;border-radius:6px;overflow-wrap:anywhere}"
        ".mg-chip-btn:hover,.mg-quote-btn:hover,.mg-pill:hover{background:var(--sel)}"
        ".mg-body-wrap{margin-top:4px;padding:8px 0}"
        ".mg-plain{white-space:pre-wrap;overflow-wrap:anywhere;font-size:14px;line-height:1.65;color:var(--ink)}"
        ".mg-plain mark{background:var(--mark-bg);color:var(--mark-ink);border-radius:3px;padding:0 2px}"
        ".mg-quote-btn{margin-top:8px}"
        ".mg-quote{margin-top:6px;padding-left:10px;border-left:2px solid var(--border);color:var(--muted);font-size:13px;line-height:1.55;white-space:pre-wrap;overflow-wrap:anywhere}"
        ".mg-acts{display:flex;flex-wrap:wrap;gap:4px;margin-top:6px}"
        ".mg-files-hdr{margin-top:10px;font-size:12px;font-weight:500;color:var(--muted)}"
        ".mg-files{display:flex;flex-wrap:wrap;gap:8px;margin-top:6px}"
        ".mg-file{display:flex;align-items:center;max-width:100%;min-height:38px;padding:3px 8px;gap:6px;border-radius:9px;border:1px solid var(--border);background:var(--subtle)}"
        ".mg-file-main{display:flex;font-size:12.5px;font-weight:550;align-items:center;gap:5px;padding:0 6px;min-height:30px;min-width:0;flex:1;color:var(--blue)}"
        ".mg-file-name{font-size:12.5px;max-width:220px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}"
        ".mg-file-sub{font-size:11.5px;color:var(--dim);white-space:nowrap}"
        ".mg-footer{display:flex;flex-wrap:wrap;gap:6px}"
        ".mg-pill{display:inline-flex;align-items:center;gap:5px;height:30px;padding:0 12px;border-radius:999px;background:var(--chip);color:var(--on-chip);font-size:12.5px;font-weight:550}"
        "@container(max-width:530px){.mg-hdr{flex-wrap:wrap}.mg-time{font-size:11px}.mg-av{display:none}.mg-plain{font-size:13.5px}.mg-pill{padding:0 9px}#mg-thread>*+*{margin-top:10px}}"
        "@container(max-width:426px){.mg-hdr{gap:4px}.mg-meta{min-width:100px}.mg-file{gap:4px}.mg-acts{gap:2px}}"
        "@media(prefers-contrast:more){.mg-pill,.mg-chip-btn,.mg-file{border:1px solid currentColor}.mg-time,.mg-sub{color:var(--ink)}}"
        "</style></head><body><div id=\"mg-thread\"></div></body></html>";
}

static NSString *threadBridgeScript(void) {
    return @"(function(){"
        "const esc=s=>String(s==null?'':s).replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;').replace(/\"/g,'&quot;');"
        "const paths={"
        "  reply:'M10 5L3 12l7 7v-4c5 0 8 1 11 4-1-8-4-10-11-10z',"
        "  replyall:'M8 5L2 12l6 7 M14 5l-6 7 6 7v-4q5 0 8 4-1-9-8-10z',"
        "  forward:'M14 5l7 7-7 7v-4c-5 0-8 1-11 4 1-8 4-10 11-10z',"
        "  download:'M12 3v12 M7 10l5 5 5-5 M4 16v4h16v-4',"
        "  paperclip:'M15 7l-8 8a2.1 2.1 0 1 0 3 3L20 8a4 4 0 1 0-6-6L4 12a6 6 0 1 0 8 8l8-8',"
        "  star:'M12 3.1 14.8 9l6.5.8-4.75 4.55 1.2 6.35L12 17.55 6.25 20.7l1.2-6.35L2.7 9.8 9.2 9Z',"
        "  plane:'M2 13l8-3V5c0-4 4-4 4 0v5l8 3v2l-8-1v4l3 2v1l-5-1-5 1v-1l3-2v-4l-8 1z',"
        "  layers:'M12 3 2 8l10 5 10-5-10-5M2 12l10 5 10-5M2 16l10 5 10-5',"
        "  book:'M12 6q-5-3-10-1v14q5-2 10 1 5-3 10-1V5q-5-2-10 1v14',"
        "  brief:'M5 7h14q2 0 2 2v9q0 2-2 2H5q-2 0-2-2V9q0-2 2-2M9 7V4h6v3M3 11q9 5 18 0M12 12v3',"
        "  film:'M3 4h18v16H3zM7 4v16m10-16v16M3 9h4m10 0h4M3 15h4m10 0h4M7 12h10',"
        "  home:'M2 11 12 3l10 8M5 10v10h14V10M10 20v-7h4v7',"
        "  social:'M12.75 8.25a3.25 3.25 0 1 1-6.5 0 3.25 3.25 0 1 1 6.5 0ZM2.5 18q0-4.2 7-4.2t7 4.2v1h-14ZM16 5.1a3.25 3.25 0 0 1 0 6.3m2 2.9c2.1.6 3.5 1.7 3.5 3.7v1H20',"
        "  drop:'M12 2Q5 11 5 15a7 7 0 1 0 14 0q0-4-7-13',"
        "  code:'M7 7l-5 5 5 5m10 0 5-5-5-5m-3-3-4 16',"
        "  ticket:'M2 5h20v5a2 2 0 0 0 0 4v5H2v-5a2 2 0 0 0 0-4zM15 5v3m0 3v2m0 3v3',"
        "  draft:'M6.5 3h7L19 8.5v11a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 5 19.5v-15A1.5 1.5 0 0 1 6.5 3ZM13 3.5V9h5.5M9 13h6m-6 4h4',"
        "  forums:'M4.5 3.5h10A1.5 1.5 0 0 1 16 5v7a1.5 1.5 0 0 1-1.5 1.5H7l-4 3.3V5a1.5 1.5 0 0 1 1.5-1.5ZM20.5 8v12.5L17 17.7H9.5',"
        "  more:'M12 5.5v.04M12 12v.04M12 18.5v.04',"
        "  up:'M6.6 14.6 12 9.2l5.4 5.4',"
        "  down:'M6.6 9.4 12 14.8l5.4-5.4',"
        "};"
        "const icon=(name,size=18)=>`<svg width=\"${size}\" height=\"${size}\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"${name==='more'?3.8:2}\" stroke-linejoin=\"round\" stroke-linecap=\"round\" aria-hidden=\"true\"><path d=\"${paths[name]}\"/></svg>`;"
        "let lastTid=null;"
        "const cache=new Map();"
        "function post(act,id,extra){window.webkit.messageHandlers.mgAction.postMessage({act:String(act),id:Number(id||0),extra:String(extra||'')});}"
        "let gutter=0;"
        "new ResizeObserver(()=>{const next=innerWidth-document.documentElement.clientWidth;"
        "if(next!==gutter){gutter=next;post('reader-gutter',gutter);}}).observe(document.documentElement);"
        "function buildCard(m){"
        "  const card=document.createElement('section');card.className='mg-card';card.dataset.mid=m.id;"
        "  const hdr=document.createElement('div');hdr.className='mg-hdr';hdr.dataset.act='toggle-msg';hdr.dataset.id=m.id;"
        "  hdr.innerHTML=`<div class=\"mg-av\" style=\"--a:${esc(m.avatarColor||'#3582e6')}\">${m.avatarGlyph&&paths[m.avatarGlyph]?icon(m.avatarGlyph,16):esc(m.avatarChar)}</div>`"
        "    +`<div class=\"mg-meta\"><div class=\"mg-from-row\"><span class=\"mg-from\" title=\"${esc(m.fromEmail)}\" aria-label=\"${esc(m.fromName)} ${esc(m.fromEmail)}\">${esc(m.fromName)}</span>`"
        "    +(m.open?`<button class=\"mg-tool mg-details-btn\" data-act=\"details\" data-id=\"${m.id}\" data-stop=\"1\" aria-expanded=\"${!!m.details?.length}\" title=\"邮件详情\">${icon(m.details?.length?'up':'down',12)}</button>`:'')"
        "    +`</div>`"
        "    +`<div class=\"mg-sub\">${esc(m.subtitle)}</div>`"
        "    +(m.open&&m.draftLabel?`<div class=\"mg-draft\">${esc(m.draftLabel)}</div>`:'')+`</div>`"
        "    +`<span class=\"mg-time\">${esc(m.time)}</span>`"
        "    +(m.open&&!m.isDraft?`<button class=\"mg-tool\" data-act=\"reply-msg\" data-id=\"${m.id}\" data-stop=\"1\" title=\"回复此邮件\">${icon('reply',15)}</button>`:'')"
        "    +(m.multi?`<button class=\"mg-tool\" data-act=\"star\" data-id=\"${m.id}\" data-extra=\"${m.star}\" data-stop=\"1\" style=\"color:${m.starred?esc(m.starColor):''}\" title=\"星标（右键切换样式）\">${m.starred?esc(m.starGlyph):icon('star',15)}</button>`:'')"
        "    +(m.open?`<button class=\"mg-tool mg-more\" title=\"邮件操作\" aria-haspopup=\"true\" aria-expanded=\"false\">${icon('more',15)}</button>`:'')"
        "    +`<button class=\"mg-tool\" data-act=\"toggle-msg\" data-id=\"${m.id}\" aria-expanded=\"${m.open}\" title=\"${m.open?'折叠邮件':'展开邮件'}\">${icon(m.open?'up':'down',15)}</button>`;"
        "  card.appendChild(hdr);"
        "  if(!m.open)return card;"
        "  const ind=document.createElement('div');"
        "  if(m.details&&m.details.length){"
        "    const det=document.createElement('div');det.className='mg-details';"
        "    det.innerHTML=m.details.map(([k,v])=>`<div class=\"mg-drow\"><span class=\"mg-dk\">${esc(k)}</span><span class=\"mg-dv\" data-act=\"copy\" data-id=\"${m.id}\" data-extra=\"${esc(v)}\" title=\"点击复制\">${esc(v)}</span></div>`).join('');"
        "    ind.appendChild(det);"
        "  }"
        "  if(m.translated){"
        "    const tr=document.createElement('div');tr.className='mg-body-wrap';"
        "    tr.innerHTML=`<button class=\"mg-link\" data-act=\"toggle-translation\" data-id=\"${m.id}\">译文显示在上方 · 查看原文</button>`;"
        "    ind.appendChild(tr);"
        "  }else{"
        "    if(m.hasHtml&&!m.forcePlain&&(m.blockedRemote>0||m.hasRemote)){"
        "      const pb=document.createElement('div');pb.className='mg-privacy';"
        "      if(m.blockedRemote>0){"
        "        pb.innerHTML=`<span>已阻止 ${m.blockedRemote} 张远程图片</span>`"
        "          +`<button class=\"mg-chip-btn\" data-act=\"load-remote\" data-id=\"${m.id}\">显示远程图片</button>`"
        "          +(m.fromEmail?`<button class=\"mg-chip-btn\" data-act=\"trust-sender\" data-id=\"${m.id}\" data-extra=\"${esc(m.fromEmail)}\">始终信任 ${esc(m.fromEmail)}</button>`:'');"
        "      }else if(m.remoteAllowed&&m.blockByDefault){"
        "        pb.innerHTML=`<span>已通过无痕代理加载远程图片</span>`"
        "          +`<button class=\"mg-chip-btn\" data-act=\"hide-remote\" data-id=\"${m.id}\">重新隐藏</button>`;"
        "      }"
        "      if(pb.innerHTML)ind.appendChild(pb);"
        "    }"
        "    const bw=document.createElement('div');bw.className='mg-body-wrap';"
        "    if(m.hasHtml&&!m.forcePlain){"
        "      const host=document.createElement('div');host.className='mg-shadow-host';"
        "      const shadow=host.attachShadow({mode:'open'});"
        "      shadow.innerHTML=m.bodyHtml;"
        "      bw.appendChild(host);"
        "    }else{"
        "      if(m.plainHtml){const pl=document.createElement('div');pl.className='mg-plain';pl.innerHTML=m.plainHtml;bw.appendChild(pl);}"
        "      if(m.quoteHtml){"
        "        const qb=document.createElement('button');qb.className='mg-quote-btn';qb.dataset.act='quote';qb.dataset.id=m.id;"
        "        qb.textContent=m.quoteOpen?'收起引用':'⋯   展开引用';bw.appendChild(qb);"
        "        if(m.quoteOpen){const q=document.createElement('div');q.className='mg-quote';q.innerHTML=m.quoteHtml;bw.appendChild(q);}"
        "      }"
        "    }"
        "    ind.appendChild(bw);"
        "  }"
        "  const acts=document.createElement('div');acts.className='mg-acts';"
        "  const btns=[];"
        "  if(m.isDraft)btns.push(`<button class=\"mg-link\" data-act=\"edit-draft\" data-id=\"${m.id}\">${esc(m.editDraftLabel)}</button>`);"
        "  if(m.hasHtml){"
        "    btns.push(`<button class=\"mg-link\" data-act=\"toggle-plain\" data-id=\"${m.id}\">${m.forcePlain?'富文本排版':'纯文本'}</button>`);"
        "    btns.push(`<button class=\"mg-link\" data-act=\"read-html\" data-id=\"${m.id}\">独立窗口预览</button>`);"
        "  }"
        "  btns.push(`<button class=\"mg-link\" data-act=\"copy-body\" data-id=\"${m.id}\">复制正文</button>`);"
        "  if(m.multi){"
        "    if(!m.isDraft){"
        "      btns.push(`<button class=\"mg-link\" data-act=\"reply-msg\" data-id=\"${m.id}\">回复此邮件</button>`);"
        "      btns.push(`<button class=\"mg-link\" data-act=\"reply-all-msg\" data-id=\"${m.id}\">回复全部</button>`);"
        "      btns.push(`<button class=\"mg-link\" data-act=\"forward-msg\" data-id=\"${m.id}\">转发此邮件</button>`);"
        "    }"
        "  }"
        "  if(m.canUnsub)btns.push(`<button class=\"mg-link\" data-act=\"unsubscribe\" data-id=\"${m.id}\">取消订阅</button>`);"
        "  const more=hdr.querySelector('.mg-more'),menu=document.createElement('div');"
        "  menu.className='mg-menu';menu.setAttribute('popover','auto');menu.innerHTML=btns.join('');"
        "  menu.addEventListener('toggle',()=>more.setAttribute('aria-expanded',String(menu.matches(':popover-open'))));"
        "  menu.addEventListener('click',()=>menu.hidePopover());"
        "  more.addEventListener('click',e=>{"
        "    e.stopPropagation();menu.showPopover();const b=more.getBoundingClientRect();"
        "    menu.style.left=Math.max(8,b.right-menu.offsetWidth)+'px';"
        "    menu.style.top=Math.max(8,Math.min(b.bottom+6,innerHeight-menu.offsetHeight-8))+'px';"
        "    menu.querySelector('button').focus({preventScroll:true});"
        "  });"
        "  card.appendChild(menu);"
        "  acts.innerHTML=`<button class=\"mg-link\" data-act=\"ask-summary\" data-id=\"${m.id}\">本封摘要</button>`"
        "    +`<button class=\"mg-link\" data-act=\"suggest-reply\" data-id=\"${m.id}\">建议回复</button>`"
        "    +`<button class=\"mg-link\" data-act=\"ask-translate\" data-id=\"${m.id}\">翻译本封</button>`;"
        "  if(m.files&&m.files.length){"
        "    const fh=document.createElement('div');fh.className='mg-files-hdr';fh.textContent=`${m.totalFiles} 个附件`;if(m.totalFiles>1)ind.appendChild(fh);"
        "    const fg=document.createElement('div');fg.className='mg-files';"
        "    for(const f of m.files){"
        "      const item=document.createElement('div');item.className='mg-file';"
        "      item.innerHTML=`<button class=\"mg-file-main\" data-act=\"file-preview\" data-id=\"${m.id}\" data-extra=\"${f.slot}\" title=\"预览 ${esc(f.name)}\">`"
        "        +`${icon('paperclip',14)}<span class=\"mg-file-name\">${esc(f.name)}</span><span class=\"mg-file-sub\">${esc(f.size)}</span></button>`"
        "        +`<button class=\"mg-tool\" data-act=\"file-save\" data-id=\"${m.id}\" data-extra=\"${f.slot}\" title=\"另存为\">${icon('download',15)}</button>`;"
        "      fg.appendChild(item);"
        "    }"
        "    if(m.hasMoreFiles){fg.insertAdjacentHTML('beforeend',`<button class=\"mg-link\" data-act=\"more-files\" data-id=\"${m.id}\">${m.showFiles?'收起':'显示全部附件'}</button>`);}"
        "    ind.appendChild(fg);"
        "  }"
        "  ind.appendChild(acts);card.appendChild(ind);return card;"
        "}"
        "document.addEventListener('click',e=>{"
        "  const el=e.target&&e.target.closest?e.target.closest('[data-act]'):null;"
        "  if(!el)return;"
        "  e.preventDefault();if(el.dataset.stop)e.stopPropagation();"
        "  post(el.dataset.act,el.dataset.id,el.dataset.extra);"
        "});"
        "document.addEventListener('contextmenu',e=>{"
        "  const el=e.target&&e.target.closest?e.target.closest('[data-act=\"star\"]'):null;"
        "  if(!el)return;"
        "  e.preventDefault();post('show-stars',el.dataset.id,'');"
        "});"
        "window.__mgRender=function(json){"
        "  const data=JSON.parse(json);"
        "  const root=document.documentElement;"
        "  root.dataset.theme=data.dark?'dark':'light';"
        "  root.dataset.split=data.split?'1':'0';"
        "  root.dataset.narrow=data.narrow?'1':'0';"
        "  const box=document.getElementById('mg-thread');"
        "  if(!box)return;"
        "  const sameThread=lastTid===data.tid;"
        "  if(!sameThread){box.innerHTML='';cache.clear();window.scrollTo(0,0);lastTid=data.tid;}"
        "  const nextIds=new Set();"
        "  let cursor=box.firstChild;"
        "  for(const m of data.messages){"
        "    nextIds.add(m.id);"
        "    const prev=cache.get(m.id);"
        "    let node;"
        "    if(prev&&prev.ver===m.ver){node=prev.node;}else{"
        "      node=buildCard(m);"
        "      if(prev){prev.node.replaceWith(node);if(cursor===prev.node)cursor=node;}"
        "      cache.set(m.id,{ver:m.ver,node});"
        "    }"
        "    if(cursor!==node){box.insertBefore(node,cursor);}else{cursor=cursor.nextSibling;}"
        "  }"
        "  for(const [id,entry] of [...cache.entries()])if(!nextIds.has(id)){entry.node.remove();cache.delete(id);}"
        "  let footer=box.querySelector('.mg-footer');"
        "  if(!footer){"
        "    footer=document.createElement('div');footer.className='mg-footer';"
        "    footer.innerHTML=`<button class=\"mg-pill\" data-act=\"reply\">${icon('reply',14)}回复</button>`"
        "      +`<button class=\"mg-pill\" data-act=\"reply-all\">${icon('replyall',14)}回复全部</button>`"
        "      +`<button class=\"mg-pill\" data-act=\"forward\">${icon('forward',14)}转发</button>`;"
        "  }"
        "  box.appendChild(footer);"
        "};"
        "})();";
}

static NSMutableArray<MGThreadWebView *> *threadViews(void) {
    static NSMutableArray *list = nil;
    if (!list) list = [NSMutableArray array];
    return list;
}
static NSMapTable<MGThreadWebView *, MGThreadBridge *> *threadBridges(void) {
    static NSMapTable *map = nil;
    if (!map) map = [NSMapTable strongToStrongObjectsMapTable];
    return map;
}
void *mg_thread_create(MGResourceHandler resFn, void *resCtx,
                       MGActionCallback actFn, void *actCtx) {
    @autoreleasepool {
        WKWebViewConfiguration *config = [WKWebViewConfiguration new];
        config.websiteDataStore = WKWebsiteDataStore.nonPersistentDataStore;
        config.defaultWebpagePreferences.allowsContentJavaScript = NO;
        config.preferences.javaScriptCanOpenWindowsAutomatically = NO;
        MGThreadBridge *bridge = [MGThreadBridge new];
        attachBlockRules(config.userContentController);
        [config setURLSchemeHandler:bridge forURLScheme:@"mailgull-cid"];
        [config setURLSchemeHandler:bridge forURLScheme:@"mailgull-remote"];
        WKUserScript *script = [[WKUserScript alloc] initWithSource:threadBridgeScript()
                                                      injectionTime:WKUserScriptInjectionTimeAtDocumentEnd
                                                   forMainFrameOnly:YES
                                                     inContentWorld:WKContentWorld.defaultClientWorld];
        [config.userContentController addUserScript:script];
        [config.userContentController addScriptMessageHandler:bridge
                                                 contentWorld:WKContentWorld.defaultClientWorld
                                                         name:@"mgAction"];
        MGThreadWebView *web = [[MGThreadWebView alloc] initWithFrame:NSMakeRect(0, 0, 720, 600)
                                                        configuration:config];
        [web setValue:@NO forKey:@"drawsBackground"];
        // WebKit sits above the GPUI surface and uses flipped coordinates.
        // Only its lower-right corner touches the window border.
        web.wantsLayer = YES;
        web.layer.maskedCorners = kCALayerMaxXMaxYCorner;
        web.layer.masksToBounds = YES;
        web.resourceHandler = resFn;
        web.resourceCtx = resCtx;
        web.actionCallback = actFn;
        web.actionCtx = actCtx;
        web.allowedMsgs = [NSSet set];
        web.navigationDelegate = bridge;
        bridge.webView = web;
        [threadViews() addObject:web];
        [threadBridges() setObject:bridge forKey:web];
        [web loadHTMLString:threadShellHtml() baseURL:nil];
        return (__bridge void *)web;
    }
}
void mg_thread_layout(void *view, float offset, float pad, float top, float radius) {
    MGThreadWebView *web = (__bridge MGThreadWebView *)view;
    if (!web || web.destroyed) return;
    if (web.layer.cornerRadius != radius) web.layer.cornerRadius = radius;
    if (web.columnOffset == offset && web.columnPadding == pad && web.columnTop == top) return;
    web.columnOffset = offset;
    web.columnPadding = pad;
    web.columnTop = top;
    [web applyColumn];
}

void mg_thread_update(void *view, const char *payloadJson, const char *remoteToken,
                      const int64_t *msgIds, size_t msgCount) {
    @autoreleasepool {
        MGThreadWebView *web = (__bridge MGThreadWebView *)view;
        if (!web || web.destroyed) return;
        NSMutableSet<NSNumber *> *ids = [NSMutableSet setWithCapacity:msgCount];
        for (size_t i = 0; i < msgCount; ++i) [ids addObject:@(msgIds[i])];
        web.allowedMsgs = ids;
        web.remoteToken = str(remoteToken);
        web.pendingPayload = str(payloadJson);
        MGThreadBridge *bridge = [threadBridges() objectForKey:web];
        [bridge flushPayload];
    }
}
void mg_thread_destroy(void *view) {
    @autoreleasepool {
        MGThreadWebView *web = (__bridge MGThreadWebView *)view;
        if (!web || web.destroyed) return;
        web.destroyed = YES;
        web.navigationDelegate = nil;
        web.resourceHandler = NULL;
        web.actionCallback = NULL;
        web.pendingPayload = nil;
        [web stopLoading];
        [web.configuration.userContentController
            removeAllScriptMessageHandlersFromContentWorld:WKContentWorld.defaultClientWorld];
        MGThreadBridge *bridge = [threadBridges() objectForKey:web];
        [bridge.activeTasks removeAllObjects];
        [threadBridges() removeObjectForKey:web];
        [threadViews() removeObject:web];
    }
}
bool mg_quarantine(const char *path){
    @autoreleasepool {
        NSURL *file=[NSURL fileURLWithPath:str(path)];
        NSDictionary *details=@{
            (__bridge NSString*)kLSQuarantineAgentNameKey:@"MailGull",
            (__bridge NSString*)kLSQuarantineTimeStampKey:[NSDate date],
            (__bridge NSString*)kLSQuarantineTypeKey:(__bridge NSString*)kLSQuarantineTypeEmailAttachment
        };
        return [file setResourceValue:details forKey:NSURLQuarantinePropertiesKey error:nil];
    }
}
void mg_preview(const char *path){
    @autoreleasepool {
        MGPreview *owner=previewController();
        owner.file=[NSURL fileURLWithPath:str(path)];
        QLPreviewPanel *panel=QLPreviewPanel.sharedPreviewPanel;
        panel.dataSource=owner;[panel reloadData];[panel makeKeyAndOrderFront:nil];
    }
}
char *mg_pdf(const uint8_t *data,size_t n){
    @autoreleasepool {
        if(!n||n>12582912)return NULL;
        PDFDocument *pdf=[[PDFDocument alloc] initWithData:[NSData dataWithBytes:data length:n]];
        NSMutableString *text=[NSMutableString string];
        for(NSUInteger i=0;i<MIN(60,pdf.pageCount) && text.length<150000;i++){
            [text appendString:[pdf pageAtIndex:i].string ?: @""];
            [text appendString:@"\n"];
        }
        return copyString(text);
    }
}
#import <sqlite3.h>

// Use the same FTS5 tokenizer and position stream for both directions of
// AROUND. No need to load, decode and tokenize the entire matched MIME body.
static void orderedNear(const Fts5ExtensionApi *api,Fts5Context *fts,
                        sqlite3_context *result,int count,sqlite3_value **values) {
    if(count!=1 || api->xPhraseCount(fts)!=2) {
        sqlite3_result_int(result,0);return;
    }
    Fts5PhraseIter left,right;
    int lc,lo,rc,ro;
    int err=api->xPhraseFirst(fts,0,&left,&lc,&lo);
    if(err==SQLITE_OK)err=api->xPhraseFirst(fts,1,&right,&rc,&ro);
    if(err!=SQLITE_OK){sqlite3_result_error_code(result,err);return;}
    int distance=sqlite3_value_int(values[0]);
    int width=api->xPhraseSize(fts,0);
    while(lc>=0 && rc>=0) {
        if(rc<lc || (rc==lc && ro-lo<width)){
            api->xPhraseNext(fts,&right,&rc,&ro);
        }else if(rc==lc && ro-lo-width<=distance){
            sqlite3_result_int(result,1);return;
        }else{
            api->xPhraseNext(fts,&left,&lc,&lo);
        }
    }
    sqlite3_result_int(result,0);
}

int mg_fts(sqlite3 *db) {
    fts5_api *api=NULL;
    sqlite3_stmt *stmt=NULL;
    int rc=sqlite3_prepare_v2(db,"SELECT fts5(?1)",-1,&stmt,NULL);
    if(rc!=SQLITE_OK)return rc;
    rc=sqlite3_bind_pointer(stmt,1,&api,"fts5_api_ptr",NULL);
    if(rc==SQLITE_OK && sqlite3_step(stmt)!=SQLITE_ROW)rc=SQLITE_ERROR;
    sqlite3_finalize(stmt);
    if(rc!=SQLITE_OK || !api)return SQLITE_ERROR;
    return api->xCreateFunction(api,"mailgull_ordered",NULL,orderedNear,NULL);
}

// Resolve time zones against the operating system's tzdata, including DST.
int64_t mg_ical_time(const char *value,const char *zone){
    @autoreleasepool {
        NSTimeZone *tz = str(zone).length ? [NSTimeZone timeZoneWithName:str(zone)] : NSTimeZone.localTimeZone;
        if (!tz) return INT64_MIN;
        NSDateFormatter *fmt=[NSDateFormatter new];
        fmt.locale=[NSLocale localeWithLocaleIdentifier:@"en_US_POSIX"];
        fmt.timeZone=tz;
        fmt.dateFormat=@"yyyyMMdd'T'HHmmss";
        NSDate *date=[fmt dateFromString:str(value)];
        return date ? (int64_t)date.timeIntervalSince1970 : INT64_MIN;
    }
}

void mg_startup_error(const char *message){
    @autoreleasepool{
        [NSApplication sharedApplication];
        NSAlert *alert=[NSAlert new];
        alert.messageText=@"MailGull 无法启动";
        alert.informativeText=str(message);
        [alert addButtonWithTitle:@"关闭"];
        [alert runModal];
    }
}
