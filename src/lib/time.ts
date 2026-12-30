// 本地时区与时间格式化：统计的「今日」边界与时间轴标签都按用户本地时区计算。

/** 本地时区相对 UTC 的分钟偏移（UTC+8 为 480）。JS 的 `getTimezoneOffset()` 方向相反。 */
export function localTzOffsetMinutes(): number {
  return -new Date().getTimezoneOffset();
}

/** 把 Unix 秒格式化为本地时间 `HH:MM`。 */
export function formatClockHM(unixSeconds: number): string {
  const date = new Date(unixSeconds * 1000);
  const hours = String(date.getHours()).padStart(2, '0');
  const minutes = String(date.getMinutes()).padStart(2, '0');
  return `${hours}:${minutes}`;
}

/** 把 Unix 秒格式化为本地日期 `MM-DD`。 */
export function formatDateMD(unixSeconds: number): string {
  const date = new Date(unixSeconds * 1000);
  const month = String(date.getMonth() + 1).padStart(2, '0');
  const day = String(date.getDate()).padStart(2, '0');
  return `${month}-${day}`;
}

/** 时间桶的起止 `HH:MM–HH:MM`；跨日的结束时刻（次日 00:00）显示为 `24:00`。 */
export function formatBucketRange(bucketStart: number, bucketSecs: number): string {
  const end = bucketStart + bucketSecs;
  const endDate = new Date(end * 1000);
  const endLabel =
    endDate.getHours() === 0 && endDate.getMinutes() === 0 && endDate.getSeconds() === 0
      ? '24:00'
      : formatClockHM(end);
  return `${formatClockHM(bucketStart)}–${endLabel}`;
}
