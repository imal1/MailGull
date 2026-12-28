#import <os/signpost.h>
void mg_trace(uint64_t number,bool start) {
    static os_log_t log;
    static dispatch_once_t once;
    dispatch_once(&once,^{log=os_log_create("app.mailgull.mac", OS_LOG_CATEGORY_POINTS_OF_INTEREST);});
    if(start)os_signpost_interval_begin(log,number,"MailSearch");
    else os_signpost_interval_end(log,number,"MailSearch");
}
